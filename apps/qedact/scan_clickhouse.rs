use std::collections::BTreeMap;
use std::time::Duration;

use clickhouse_adapter::quoted_name;
use detection::read_policy;
use engine::{Detector, Policy};
use http::{Client, Headers, Url};
use json::Value;
use json_redaction::{Part, Step};
use service::incoming::printable_name;
use telemetry::log::fail;

const USAGE: &str = "qedact scan-clickhouse --url URL [--database NAME] [--table NAME] [--rows N] [--policy FILE] [--models DIR]

Reads the first rows of ClickHouse's tables and counts what it finds in them, by database, table,
column and entity. It never shows a value, and asks with readonly=1, so it can't change anything.
Exits 0 when it could read every table, whatever it found, and 1 if it couldn't.
  --url URL        ClickHouse's HTTP interface, as http(s)://host:8123
  --database NAME  only this database; without it, all but ClickHouse's own
  --table NAME     only tables of this name
  --rows N         rows to read of each table (1000)
  --policy FILE    the policy (QEDACT_POLICY, or /etc/qedact/qedact.toml)
  --models DIR     run the policy's name models too, from this folder; without it, only patterns,
                   words and keys are tried, and most names are missed
QEDACT_CLICKHOUSE_USER and QEDACT_CLICKHOUSE_PASSWORD hold the user and password, if it needs any.";

const TIMEOUT: Duration = Duration::from_secs(120);
const CACHED_TEXTS: usize = 100_000;
const APP: &str = "scan-clickhouse";
const COLUMNS_QUERY: &str = "SELECT database, table, name, type, default_kind FROM system.columns \
     WHERE database NOT IN ('system', 'information_schema', 'INFORMATION_SCHEMA') ORDER BY database, table, position FORMAT JSONEachRow";
const TABLES_QUERY: &str = "SELECT database, name AS table, engine FROM system.tables \
     WHERE database NOT IN ('system', 'information_schema', 'INFORMATION_SCHEMA') ORDER BY database, table FORMAT JSONEachRow";
const STORING_ENGINES: [&str; 4] = ["Memory", "Log", "TinyLog", "StripeLog"];

struct Options {
    url: Url,
    database: Option<String>,
    table: Option<String>,
    rows: u64,
    policy_path: String,
    models_folder: Option<String>,
}

fn parse_options(mut arguments: impl Iterator<Item = String>, default_policy_path: String) -> Result<Options, String> {
    let mut url = None;
    let (mut database, mut table, mut rows, mut policy_path, mut models_folder) = (None, None, 1000, default_policy_path, None);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
        match argument.as_str() {
            "--url" => url = Some(Url::parse(&value()?)?),
            "--database" => database = Some(value()?),
            "--table" => table = Some(value()?),
            "--rows" => rows = value()?.parse().map_err(|_| "--rows needs a number".to_string())?,
            "--policy" => policy_path = value()?,
            "--models" => models_folder = Some(value()?),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => return Err(format!("unknown argument {argument}\n\n{USAGE}")),
        }
    }
    let url = url.ok_or_else(|| format!("--url is needed\n\n{USAGE}"))?;
    Ok(Options { url, database, table, rows, policy_path, models_folder })
}

struct ClickHouse {
    client: Client,
    headers: Headers,
}

impl ClickHouse {
    fn open(url: &Url) -> Result<ClickHouse, String> {
        let mut headers = Headers::new();
        for (header, variable) in [("X-ClickHouse-User", "QEDACT_CLICKHOUSE_USER"), ("X-ClickHouse-Key", "QEDACT_CLICKHOUSE_PASSWORD")] {
            if let Some(value) = settings::text(variable) {
                headers.add(header, &value);
            }
        }
        Ok(ClickHouse { client: service::outgoing::client(url, TIMEOUT, None, "--url")?, headers })
    }

    fn rows(&self, query: &str) -> Result<Vec<Value>, String> {
        let response = self.client.send("POST", "/?readonly=1", &self.headers, query.as_bytes()).map_err(|error| error.to_string())?;
        if response.status != 200 {
            let code = response.headers.get("X-ClickHouse-Exception-Code").unwrap_or("unknown");
            return Err(format!("ClickHouse answered {}, with its error code {code}", response.status));
        }
        let text = String::from_utf8(response.body).map_err(|_| "it holds text that isn't UTF-8".to_string())?;
        let lines = text.lines().filter(|line| !line.is_empty());
        lines.map(|line| json::parse(line).map_err(|_| "ClickHouse stopped with an error while reading it".to_string())).collect()
    }
}

struct Table {
    database: String,
    name: String,
    engine: String,
    columns: Vec<String>,
}

fn text_of(row: &Value, name: &str) -> String {
    row.get(name).and_then(Value::as_str).unwrap_or("").to_string()
}

fn is_readable(column: &Value) -> bool {
    !text_of(column, "type").contains("AggregateFunction(") && !matches!(text_of(column, "default_kind").as_str(), "ALIAS" | "EPHEMERAL")
}

fn tables(options: &Options, tables: &[Value], columns: &[Value]) -> Vec<Table> {
    let mut found: Vec<Table> = tables
        .iter()
        .map(|table| Table { database: text_of(table, "database"), name: text_of(table, "table"), engine: text_of(table, "engine"), columns: Vec::new() })
        .filter(|table| options.database.as_ref().map_or(true, |database| *database == table.database))
        .filter(|table| options.table.as_ref().map_or(true, |name| *name == table.name))
        .collect();
    for column in columns.iter().filter(|column| is_readable(column)) {
        let (database, name) = (text_of(column, "database"), text_of(column, "table"));
        if let Some(table) = found.iter_mut().find(|table| table.database == database && table.name == name) {
            table.columns.push(text_of(column, "name"));
        }
    }
    found
}

impl Table {
    fn stores_rows(&self) -> bool {
        self.engine.ends_with("MergeTree") || STORING_ENGINES.contains(&self.engine.as_str())
    }

    fn sample_query(&self, rows: u64) -> String {
        let columns: Vec<String> = self.columns.iter().map(|column| quoted_name(column)).collect();
        format!("SELECT {} FROM {}.{} LIMIT {rows} FORMAT JSONEachRow", columns.join(", "), quoted_name(&self.database), quoted_name(&self.name))
    }
}

fn label_length(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('<')?;
    let length = inside.find('>')?;
    let is_label = length > 0 && inside.bytes().take(length).all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    is_label.then_some(length + 2)
}

fn without_labels(value: Value) -> Value {
    match value {
        Value::String(text) => {
            let mut kept = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(at) = rest.find('<') {
                kept.push_str(&rest[..at]);
                rest = &rest[at..];
                let skipped = label_length(rest);
                if skipped.is_none() {
                    kept.push('<');
                }
                rest = &rest[skipped.unwrap_or(1)..];
            }
            kept.push_str(rest);
            Value::String(kept)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(without_labels).collect()),
        Value::Object(members) => Value::Object(members.into_iter().map(|(name, member)| (name, without_labels(member))).collect()),
        other => other,
    }
}

#[derive(Default, Debug, PartialEq)]
struct Count {
    values: usize,
    rows: usize,
}

type Counts = BTreeMap<(String, String), Count>;

fn counts(policy: &Policy, detector: &Detector, rows: Vec<Value>) -> Result<Counts, String> {
    let inspected = json_redaction::inspect(policy, detector, APP, rows.into_iter().map(without_labels).collect()).map_err(|refusal| refusal.reason().to_string())?;
    let mut counts = Counts::new();
    for found in &inspected.found {
        let mut in_this_row: Vec<(String, String)> = Vec::new();
        for found in found {
            let column = match found.steps.as_slice() {
                [Step::Member(_)] if found.part == Part::Name => "*".to_string(),
                [Step::Member(column), ..] => printable_name(column),
                _ => "*".to_string(),
            };
            let place = (column, found.hit.entity.clone());
            let count = counts.entry(place.clone()).or_default();
            count.values += 1;
            if !in_this_row.contains(&place) {
                count.rows += 1;
                in_this_row.push(place);
            }
        }
    }
    Ok(counts)
}

fn described(table: &Table, rows: usize, counts: &Counts) -> String {
    let mut report = format!("{}.{}: {rows} rows read", printable_name(&table.database), printable_name(&table.name));
    report.push_str(if counts.is_empty() { ", nothing found\n" } else { "\n" });
    for ((column, entity), count) in counts {
        report.push_str(&format!("    {column:<32} {entity:<32} {} in {} rows\n", count.values, count.rows));
    }
    report
}

pub fn scan(arguments: impl Iterator<Item = String>, default_policy_path: String) {
    let options = parse_options(arguments, default_policy_path).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    let policy = read_policy(&options.policy_path).unwrap_or_else(|error| fail(&error));
    let detector = match &options.models_folder {
        Some(folder) => Detector::new(&policy, folder, CACHED_TEXTS).unwrap_or_else(|error| fail(&error)),
        None => {
            eprintln!("no --models, so most names will be missed");
            Detector::patterns_only(CACHED_TEXTS)
        }
    };
    let clickhouse = ClickHouse::open(&options.url).unwrap_or_else(|error| fail(&error));
    let listed = |query: &str| clickhouse.rows(query).unwrap_or_else(|error| fail(&format!("listing the tables: {error}")));
    let tables = tables(&options, &listed(TABLES_QUERY), &listed(COLUMNS_QUERY));
    if tables.is_empty() {
        fail("this user can see no such table");
    }
    let mut unread = 0;
    for table in &tables {
        if !table.stores_rows() || table.columns.is_empty() {
            println!("{}.{}: not read, its engine is {}", printable_name(&table.database), printable_name(&table.name), table.engine);
            continue;
        }
        let read = clickhouse.rows(&table.sample_query(options.rows));
        let counted = read.and_then(|rows| Ok((rows.len(), counts(&policy, &detector, rows)?)));
        match counted {
            Ok((rows, counts)) => print!("{}", described(table, rows, &counts)),
            Err(error) => {
                unread += 1;
                println!("{}.{}: couldn't be read: {error}", printable_name(&table.database), printable_name(&table.name));
            }
        }
    }
    if unread > 0 {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(arguments: &[&str]) -> Result<Options, String> {
        parse_options(arguments.iter().map(|argument| argument.to_string()).collect::<Vec<_>>().into_iter(), "default".to_string())
    }

    fn rows(text: &str) -> Vec<Value> {
        text.lines().map(|line| json::parse(line).unwrap()).collect()
    }

    #[test]
    fn a_sample_quotes_every_name_and_leaves_out_what_is_computed() {
        let listed = rows("{\"database\":\"d`; DROP\",\"table\":\"t\\\\\",\"engine\":\"ReplicatedMergeTree\"}\n{\"database\":\"other\",\"table\":\"q\",\"engine\":\"Kafka\"}");
        let column = |name: &str, kind: &str, data_type: &str| rows(&format!("{{\"database\":\"d`; DROP\",\"table\":\"t\\\\\",\"name\":\"{name}\",\"type\":\"{data_type}\",\"default_kind\":\"{kind}\"}}")).remove(0);
        let columns = [column("a`b", "", "String"), column("c", "ALIAS", "String"), column("d", "", "AggregateFunction(sum, UInt8)"), column("e", "MATERIALIZED", "Date")];
        let all = tables(&options(&["--url", "http://127.0.0.1:8123"]).unwrap(), &listed, &columns);
        assert_eq!(all[0].sample_query(5), "SELECT `a\\`b`, `e` FROM `d\\`; DROP`.`t\\\\` LIMIT 5 FORMAT JSONEachRow");
        assert!(all[0].stores_rows() && !all[1].stores_rows());
        assert_eq!(tables(&options(&["--url", "http://127.0.0.1:8123", "--database", "other"]).unwrap(), &listed, &columns).len(), 1);
        assert!(options(&[]).is_err() && options(&["--url"]).is_err() && options(&["--rows", "many"]).is_err());
    }

    #[test]
    fn labels_left_by_an_earlier_redaction_are_not_counted() {
        let row = rows("{\"a\":[\"<PERSON> < <US_SSN>, <b> <PERSON\"]}").remove(0);
        assert_eq!(json::to_string(&without_labels(row)), "{\"a\":[\" < , <b> <PERSON\"]}");
        let policy = Policy::parse("[keys]\nredact = ['patient']").unwrap();
        assert!(counts(&policy, &Detector::patterns_only(0), rows("{\"patient\":\"<PERSON>\"}")).unwrap().is_empty());
    }

    #[test]
    fn counts_by_column_and_entity_and_shows_no_value() {
        let policy = Policy::parse("").unwrap();
        let read = rows("{\"note\":\"SSN 536-22-8814 and SSN 536-22-8815\",\"extra\":{\"k\":\"ada.okafor@example.org\"}}\n{\"note\":\"SSN 536-22-8814\"}");
        let counts = counts(&policy, &Detector::patterns_only(0), read).unwrap();
        assert_eq!(counts.get(&("note".to_string(), "US_SSN".to_string())), Some(&Count { values: 3, rows: 2 }));
        let table = Table { database: "clinic".to_string(), name: "visits".to_string(), engine: "Memory".to_string(), columns: Vec::new() };
        let report = described(&table, 2, &counts);
        assert!(report.starts_with("clinic.visits: 2 rows read\n") && report.contains("extra") && !report.contains("8814") && !report.contains("ada"), "{report}");
    }
}

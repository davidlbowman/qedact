use std::collections::BTreeMap;

use clickhouse_adapter::quoted_name;
use detection::read_policy;
use engine::{Detector, Policy};
use json::Value;
use json_redaction::{Part, Step};
use service::incoming::printable_name;
use telemetry::log::fail;

use crate::clickhouse_tables::{exit_with_usage_error, ClickHouse, Column, Selection, Table};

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

const CACHED_TEXTS: usize = 100_000;
const APP: &str = "scan-clickhouse";
const STORING_ENGINES: [&str; 4] = ["Memory", "Log", "TinyLog", "StripeLog"];

struct Options {
    selection: Selection,
    rows: u64,
    models_folder: Option<String>,
}

fn parse_options(arguments: impl Iterator<Item = String>, default_policy_path: String) -> Result<Options, String> {
    let (mut rows, mut models_folder) = (1000, None);
    let selection = Selection::parse(arguments, default_policy_path, USAGE, &mut |argument, value| {
        match argument {
            "--rows" => rows = value()?.parse().map_err(|_| "--rows needs a number".to_string())?,
            "--models" => models_folder = Some(value()?),
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    Ok(Options { selection, rows, models_folder })
}

fn stores_rows(table: &Table) -> bool {
    table.engine.ends_with("MergeTree") || STORING_ENGINES.contains(&table.engine.as_str())
}

fn is_readable(column: &Column) -> bool {
    !column.data_type.contains("AggregateFunction(") && !matches!(column.default_kind.as_str(), "ALIAS" | "EPHEMERAL")
}

fn sample_query(table: &Table, rows: u64) -> Option<String> {
    let columns: Vec<String> = table.columns.iter().filter(|column| is_readable(column)).map(|column| quoted_name(&column.name)).collect();
    (!columns.is_empty()).then(|| format!("SELECT {} FROM {}.{} LIMIT {rows} FORMAT JSONEachRow", columns.join(", "), quoted_name(&table.database), quoted_name(&table.name)))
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
    let mut report = format!("{}: {rows} rows read", table.shown());
    report.push_str(if counts.is_empty() { ", nothing found\n" } else { "\n" });
    for ((column, entity), count) in counts {
        report.push_str(&format!("    {column:<32} {entity:<32} {} in {} rows\n", count.values, count.rows));
    }
    report
}

pub fn scan(arguments: impl Iterator<Item = String>, default_policy_path: String) {
    let options = parse_options(arguments, default_policy_path).unwrap_or_else(|error| exit_with_usage_error(&error));
    let policy = read_policy(&options.selection.policy_path).unwrap_or_else(|error| fail(&error));
    let detector = match &options.models_folder {
        Some(folder) => Detector::new(&policy, folder, CACHED_TEXTS).unwrap_or_else(|error| fail(&error)),
        None => {
            eprintln!("no --models, so most names will be missed");
            Detector::patterns_only(CACHED_TEXTS)
        }
    };
    let clickhouse = ClickHouse::open(&options.selection.url).unwrap_or_else(|error| fail(&error));
    let tables = clickhouse.tables(&options.selection).unwrap_or_else(|error| fail(&error));
    let mut unread = 0;
    for table in &tables {
        let Some(query) = sample_query(table, options.rows).filter(|_| stores_rows(table)) else {
            println!("{}: not read, its engine is {}", table.shown(), table.engine);
            continue;
        };
        let counted = clickhouse.rows(&query).and_then(|rows| Ok((rows.len(), counts(&policy, &detector, rows)?)));
        match counted {
            Ok((rows, counts)) => print!("{}", described(table, rows, &counts)),
            Err(error) => {
                unread += 1;
                println!("{}: couldn't be read: {error}", table.shown());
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
        let column = |name: &str, default_kind: &str, data_type: &str| Column { name: name.to_string(), data_type: data_type.to_string(), default_kind: default_kind.to_string() };
        let table = |engine: &str, columns: Vec<Column>| Table { database: "d`; DROP".to_string(), name: "t\\".to_string(), engine: engine.to_string(), columns };
        let columns = vec![column("a`b", "", "String"), column("c", "ALIAS", "String"), column("d", "", "AggregateFunction(sum, UInt8)"), column("e", "MATERIALIZED", "Date")];
        let stored = table("ReplicatedMergeTree", columns);
        assert_eq!(sample_query(&stored, 5).unwrap(), "SELECT `a\\`b`, `e` FROM `d\\`; DROP`.`t\\\\` LIMIT 5 FORMAT JSONEachRow");
        assert!(stores_rows(&stored) && !stores_rows(&table("Kafka", Vec::new())));
        assert!(sample_query(&table("Memory", Vec::new()), 5).is_none());
        assert!(options(&[]).is_err() && options(&["--url"]).is_err() && options(&["--rows", "many"]).is_err());
        let parsed = options(&["--rows", "7", "--url", "http://127.0.0.1:8123", "--table", "visits"]).unwrap();
        assert_eq!((parsed.rows, parsed.selection.table.as_deref()), (7, Some("visits")));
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

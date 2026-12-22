use std::time::Duration;

use http::{Client, Headers, Url};
use json::Value;
use service::incoming::printable_name;

const TIMEOUT: Duration = Duration::from_secs(120);
const COLUMNS_QUERY: &str = "SELECT database, table, name, type, default_kind FROM system.columns \
     WHERE database NOT IN ('system', 'information_schema', 'INFORMATION_SCHEMA') ORDER BY database, table, position FORMAT JSONEachRow";
const TABLES_QUERY: &str = "SELECT database, name AS table, engine FROM system.tables \
     WHERE database NOT IN ('system', 'information_schema', 'INFORMATION_SCHEMA') ORDER BY database, table FORMAT JSONEachRow";

pub struct Selection {
    pub url: Url,
    pub database: Option<String>,
    pub table: Option<String>,
    pub policy_path: String,
}

type NextValue<'a> = &'a mut dyn FnMut() -> Result<String, String>;

impl Selection {
    pub fn parse(
        mut arguments: impl Iterator<Item = String>,
        default_policy_path: String,
        usage: &str,
        take_other: &mut dyn FnMut(&str, NextValue) -> Result<bool, String>,
    ) -> Result<Selection, String> {
        let (mut url, mut database, mut table, mut policy_path) = (None, None, None, default_policy_path);
        while let Some(argument) = arguments.next() {
            let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
            match argument.as_str() {
                "--url" => url = Some(Url::parse(&value()?)?),
                "--database" => database = Some(value()?),
                "--table" => table = Some(value()?),
                "--policy" => policy_path = value()?,
                "-h" | "--help" => {
                    println!("{usage}");
                    std::process::exit(0);
                }
                other => {
                    if !take_other(other, &mut value)? {
                        return Err(format!("unknown argument {argument}\n\n{usage}"));
                    }
                }
            }
        }
        let url = url.ok_or_else(|| format!("--url is needed\n\n{usage}"))?;
        Ok(Selection { url, database, table, policy_path })
    }

    fn includes(&self, table: &Table) -> bool {
        self.database.as_ref().map_or(true, |database| *database == table.database) && self.table.as_ref().map_or(true, |name| *name == table.name)
    }
}

pub fn exit_with_usage_error(error: &str) -> ! {
    eprintln!("{error}");
    std::process::exit(2)
}

pub struct Column {
    pub name: String,
    pub data_type: String,
    pub default_kind: String,
}

pub struct Table {
    pub database: String,
    pub name: String,
    pub engine: String,
    pub columns: Vec<Column>,
}

impl Table {
    pub fn shown(&self) -> String {
        format!("{}.{}", printable_name(&self.database), printable_name(&self.name))
    }
}

fn text_of(row: &Value, name: &str) -> String {
    row.get(name).and_then(Value::as_str).unwrap_or("").to_string()
}

fn selected_tables(selection: &Selection, tables: &[Value], columns: &[Value]) -> Vec<Table> {
    let mut found: Vec<Table> = tables
        .iter()
        .map(|table| Table { database: text_of(table, "database"), name: text_of(table, "table"), engine: text_of(table, "engine"), columns: Vec::new() })
        .filter(|table| selection.includes(table))
        .collect();
    for column in columns {
        let (database, name) = (text_of(column, "database"), text_of(column, "table"));
        if let Some(table) = found.iter_mut().find(|table| table.database == database && table.name == name) {
            table.columns.push(Column { name: text_of(column, "name"), data_type: text_of(column, "type"), default_kind: text_of(column, "default_kind") });
        }
    }
    found
}

pub struct ClickHouse {
    client: Client,
    headers: Headers,
}

impl ClickHouse {
    pub fn open(url: &Url) -> Result<ClickHouse, String> {
        let mut headers = Headers::new();
        for (header, variable) in [("X-ClickHouse-User", "QEDACT_CLICKHOUSE_USER"), ("X-ClickHouse-Key", "QEDACT_CLICKHOUSE_PASSWORD")] {
            if let Some(value) = settings::text(variable) {
                headers.add(header, &value);
            }
        }
        Ok(ClickHouse { client: service::outgoing::client(url, TIMEOUT, None, "--url")?, headers })
    }

    pub fn rows(&self, query: &str) -> Result<Vec<Value>, String> {
        let response = self.client.send("POST", "/?readonly=1", &self.headers, query.as_bytes()).map_err(|error| error.to_string())?;
        if response.status != 200 {
            let code = response.headers.get("X-ClickHouse-Exception-Code").unwrap_or("unknown");
            return Err(format!("ClickHouse answered {}, with its error code {code}", response.status));
        }
        let text = String::from_utf8(response.body).map_err(|_| "it holds text that isn't UTF-8".to_string())?;
        let lines = text.lines().filter(|line| !line.is_empty());
        lines.map(|line| json::parse(line).map_err(|_| "ClickHouse stopped with an error while reading it".to_string())).collect()
    }

    pub fn tables(&self, selection: &Selection) -> Result<Vec<Table>, String> {
        let listed = |query: &str| self.rows(query).map_err(|error| format!("listing the tables: {error}"));
        let tables = selected_tables(selection, &listed(TABLES_QUERY)?, &listed(COLUMNS_QUERY)?);
        if tables.is_empty() {
            return Err("this user can see no such table".to_string());
        }
        Ok(tables)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_selected_table_gets_its_own_columns() {
        let rows = |text: &str| -> Vec<Value> { text.lines().map(|line| json::parse(line).unwrap()).collect() };
        let tables = rows("{\"database\":\"clinic\",\"table\":\"visits\",\"engine\":\"MergeTree\"}\n{\"database\":\"other\",\"table\":\"visits\",\"engine\":\"Log\"}");
        let columns = rows("{\"database\":\"clinic\",\"table\":\"visits\",\"name\":\"note\",\"type\":\"String\"}\n{\"database\":\"other\",\"table\":\"visits\",\"name\":\"seen\",\"type\":\"Date\",\"default_kind\":\"ALIAS\"}");
        let selection = |arguments: &[&str]| Selection::parse(arguments.iter().map(|argument| argument.to_string()), String::new(), "", &mut |_, _| Ok(false)).unwrap();
        let all = selected_tables(&selection(&["--url", "http://127.0.0.1:8123"]), &tables, &columns);
        assert_eq!(all.iter().map(|table| (table.shown(), table.columns[0].name.as_str())).collect::<Vec<_>>(), [("clinic.visits".to_string(), "note"), ("other.visits".to_string(), "seen")]);
        let one = selected_tables(&selection(&["--url", "http://127.0.0.1:8123", "--database", "other"]), &tables, &columns);
        assert_eq!((one.len(), one[0].columns[0].default_kind.as_str()), (1, "ALIAS"));
    }
}

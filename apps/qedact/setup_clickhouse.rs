use detection::read_policy;
use engine::{key_spellings, Policy};
use service::incoming::printable_name;
use telemetry::log::fail;

use crate::clickhouse_tables::{ClickHouse, Column, Selection, Table};
use crate::command_line::exit_with_usage_error;

const USAGE: &str = "qedact setup-clickhouse --url URL [--database NAME] [--table NAME] [--policy FILE]

Lists the date columns of ClickHouse's tables, says which look like a system's own timestamps, and
prints a QEDACT_CLICKHOUSE_KEEP_COLUMNS with only those, to review and paste. It reads the names and
types of columns, never a row, and asks with readonly=1, so it can't change anything.
  --url URL        ClickHouse's HTTP interface, as http(s)://host:8123
  --database NAME  only this database; without it, all but ClickHouse's own
  --table NAME     only tables of this name
  --policy FILE    the policy, whose keys say which dates are about a person (QEDACT_POLICY, or
                   /etc/qedact/qedact.toml)
QEDACT_CLICKHOUSE_USER and QEDACT_CLICKHOUSE_PASSWORD hold the user and password, if it needs any.";

const DATE_TYPES: [&str; 4] = ["Date", "Date32", "DateTime", "DateTime64"];
const WRAPPERS: [&str; 3] = ["Nullable(", "LowCardinality(", "Array("];
const PREFIXES_OF_A_ROW: [&str; 5] = ["row_", "record_", "db_", "etl_", "_"];
const WHAT_SYSTEMS_DO: [&str; 11] = ["created", "updated", "modified", "inserted", "ingested", "loaded", "synced", "indexed", "exported", "imported", "deleted"];
const SUFFIXES_OF_A_TIME: [&str; 6] = ["_at", "_on", "_ts", "_time", "_date", "_timestamp"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    System,
    Person,
    Unsure,
}

impl Kind {
    fn described(self) -> &'static str {
        match self {
            Kind::System => "looks like a system's timestamp: suggested below",
            Kind::Person => "looks like it's about a person: not suggested",
            Kind::Unsure => "can't tell from its name: not suggested",
        }
    }
}

fn holds_dates(data_type: &str) -> bool {
    let unwrapped = WRAPPERS.iter().find_map(|wrapper| data_type.strip_prefix(wrapper));
    unwrapped.map_or_else(|| DATE_TYPES.contains(&data_type.split(['(', ')']).next().unwrap_or("")), holds_dates)
}

fn is_a_system_time(name: &str) -> bool {
    let name = PREFIXES_OF_A_ROW.iter().find_map(|prefix| name.strip_prefix(prefix)).unwrap_or(name);
    SUFFIXES_OF_A_TIME.iter().filter_map(|suffix| name.strip_suffix(suffix)).any(|done| WHAT_SYSTEMS_DO.contains(&done))
}

fn kind_of(policy: &Policy, column: &str) -> Kind {
    if policy.redacts_key(column) || policy.keyed_value_entity(column).is_some() {
        Kind::Person
    } else if key_spellings(column).iter().any(|spelling| is_a_system_time(spelling)) {
        Kind::System
    } else {
        Kind::Unsure
    }
}

fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn takes_dates(column: &Column) -> bool {
    holds_dates(&column.data_type) && !matches!(column.default_kind.as_str(), "ALIAS" | "MATERIALIZED")
}

struct Suggestion {
    report: String,
    kept: Vec<String>,
}

fn suggest(policy: &Policy, tables: &[Table]) -> Suggestion {
    let mut suggestion = Suggestion { report: String::new(), kept: Vec::new() };
    for table in tables.iter().filter(|table| !table.engine.ends_with("View") && !table.name.starts_with(".inner")) {
        let dates: Vec<&Column> = table.columns.iter().filter(|column| takes_dates(column)).collect();
        if dates.is_empty() {
            continue;
        }
        suggestion.report.push_str(&format!("{}\n", table.shown()));
        for column in dates {
            let kind = kind_of(policy, &column.name);
            let can_be_listed = [&table.database, &table.name, &column.name].into_iter().all(|name| is_plain(name));
            let described = if kind == Kind::System && !can_be_listed { "looks like a system's timestamp: add it by hand, its name has unusual characters" } else { kind.described() };
            suggestion.report.push_str(&format!("    {:<32} {:<28} {described}\n", printable_name(&column.name), printable_name(&column.data_type)));
            if kind == Kind::System && can_be_listed {
                suggestion.kept.push(format!("{}.{}.{}", table.database, table.name, column.name));
            }
        }
    }
    suggestion
}

fn advice(suggestion: &Suggestion) -> String {
    if suggestion.report.is_empty() {
        return "No table has a date column, so there is nothing to set.".to_string();
    }
    let setting = if suggestion.kept.is_empty() {
        "No column looks like a system's timestamp, so there is no setting to suggest.".to_string()
    } else {
        format!(
            "Review this before you use it. The columns in it are stored as they are. If one can hold the\n\
             date of a visit, a birth or anything else about a person, take it out:\n\nQEDACT_CLICKHOUSE_KEEP_COLUMNS={}",
            suggestion.kept.join(",")
        )
    };
    format!(
        "{}\n{setting}\n\nAn INSERT with a date in any other column is refused. For each, add it to the setting if you may\n\
         store it, or set QEDACT_CLICKHOUSE_TYPED_COLUMNS=null to store null in all of them, or 1970-01-01\n\
         where a column isn't Nullable.",
        suggestion.report
    )
}

pub fn setup(arguments: impl Iterator<Item = String>, default_policy_path: String) {
    let selection = Selection::parse(arguments, default_policy_path, USAGE, &mut |_, _| Ok(false)).unwrap_or_else(|error| exit_with_usage_error(&error));
    let policy = read_policy(&selection.policy_path).unwrap_or_else(|error| fail(&error));
    let clickhouse = ClickHouse::open(&selection.url).unwrap_or_else(|error| fail(&error));
    let tables = clickhouse.tables(&selection).unwrap_or_else(|error| fail(&error));
    println!("{}", advice(&suggest(&policy, &tables)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped_policy() -> Policy {
        Policy::parse(include_str!("qedact.toml")).unwrap()
    }

    fn table(name: &str, engine: &str, columns: &[(&str, &str, &str)]) -> Table {
        let columns = columns.iter().map(|(name, data_type, default_kind)| Column { name: name.to_string(), data_type: data_type.to_string(), default_kind: default_kind.to_string() });
        Table { database: "clinic".to_string(), name: name.to_string(), engine: engine.to_string(), columns: columns.collect() }
    }

    #[test]
    fn only_a_systems_own_timestamps_are_suggested() {
        let policy = shipped_policy();
        for name in ["created_at", "updatedAt", "inserted_on", "_ingested_at", "row_created_time", "CREATED_AT"] {
            assert_eq!(kind_of(&policy, name), Kind::System, "{name}");
        }
        for name in ["visit_date", "dob", "patient_created_at", "birthDate", "admission_date", "date_of_death"] {
            assert_eq!(kind_of(&policy, name), Kind::Person, "{name}");
        }
        for name in ["seen_at", "date", "event_time", "timestamp", "received_at", "specimen_created_at", "created"] {
            assert_eq!(kind_of(&policy, name), Kind::Unsure, "{name}");
        }
    }

    #[test]
    fn a_date_is_recognized_by_its_whole_type() {
        for data_type in ["Date", "Date32", "DateTime('UTC')", "Nullable(DateTime64(3, 'UTC'))", "Array(Nullable(Date))"] {
            assert!(holds_dates(data_type), "{data_type}");
        }
        for data_type in ["String", "Enum8('Date' = 1)", "Tuple(Date, String)", "Map(String, Date)", "IntervalDay"] {
            assert!(!holds_dates(data_type), "{data_type}");
        }
    }

    #[test]
    fn the_setting_names_each_column_in_full_and_leaves_out_what_no_insert_fills() {
        let visits = table("visits", "MergeTree", &[("created_at", "DateTime", ""), ("visit_date", "Date", ""), ("updated_at", "DateTime", "MATERIALIZED"), ("note", "String", "")]);
        let odd = table("odd;name", "Log", &[("created_at", "Date", "")]);
        let view = table("latest", "MaterializedView", &[("created_at", "DateTime", "")]);
        let suggestion = suggest(&shipped_policy(), &[visits, odd, view]);
        assert_eq!(suggestion.kept, ["clinic.visits.created_at"]);
        assert!(suggestion.report.contains("visit_date") && suggestion.report.contains("by hand") && !suggestion.report.contains("latest") && !suggestion.report.contains("updated_at"));
        let advice = advice(&suggestion);
        assert!(advice.contains("\nQEDACT_CLICKHOUSE_KEEP_COLUMNS=clinic.visits.created_at\n"), "{advice}");
    }
}

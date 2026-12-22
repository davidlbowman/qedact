use http::Headers;

use crate::statement::Statement;

const FORWARDED_HEADERS: [&str; 4] = ["Authorization", "X-ClickHouse-User", "X-ClickHouse-Key", "X-ClickHouse-Database"];
const CREDENTIALS: [&str; 2] = ["user", "password"];
const NAMES_AND_TOKENS: [&str; 6] = ["database", "role", "quota_key", "query_id", "session_id", INSERT_DEDUPLICATION_TOKEN];
const QUERY: &str = "query";
const DATABASE: &str = "database";
const LONGEST_CLOSED_VALUE: usize = 32;

pub const INSERT_DEDUPLICATION_TOKEN: &str = "insert_deduplication_token";

const CLOSED_SETTINGS: [&str; 48] = [
    "async_insert",
    "async_insert_busy_timeout_max_ms",
    "async_insert_busy_timeout_min_ms",
    "async_insert_busy_timeout_ms",
    "async_insert_deduplicate",
    "async_insert_max_data_size",
    "async_insert_max_query_number",
    "async_insert_use_adaptive_busy_timeout",
    "buffer_size",
    "client_protocol_version",
    "date_time_input_format",
    "deduplicate_blocks_in_dependent_materialized_views",
    "default_format",
    "distributed_foreground_insert",
    "enable_http_compression",
    "http_headers_progress_interval_ms",
    "input_format_defaults_for_omitted_fields",
    "input_format_import_nested_json",
    "input_format_json_ignore_unnecessary_fields",
    "input_format_json_read_arrays_as_strings",
    "input_format_json_read_bools_as_numbers",
    "input_format_json_read_bools_as_strings",
    "input_format_json_read_numbers_as_strings",
    "input_format_json_read_objects_as_strings",
    "input_format_null_as_default",
    "input_format_parallel_parsing",
    "input_format_skip_unknown_fields",
    "insert_deduplicate",
    "insert_distributed_sync",
    "insert_null_as_default",
    "insert_quorum",
    "insert_quorum_parallel",
    "insert_quorum_timeout",
    "log_queries",
    "max_execution_time",
    "max_insert_block_size",
    "max_insert_threads",
    "max_memory_usage",
    "max_partitions_per_insert_block",
    "min_insert_block_size_bytes",
    "min_insert_block_size_rows",
    "optimize_on_insert",
    "parallel_view_processing",
    "priority",
    "send_progress_in_http_headers",
    "session_timeout",
    "wait_end_of_query",
    "wait_for_async_insert",
];
const WAIT_FOR_ASYNC_INSERT_TIMEOUT: &str = "wait_for_async_insert_timeout";

#[derive(Debug, PartialEq)]
pub struct Parameters {
    pub query: String,
    pairs: Vec<(String, String)>,
}

fn is_closed_value(value: &str) -> bool {
    value.len() <= LONGEST_CLOSED_VALUE
        && (value.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.' || byte == b'-') || value.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_'))
}

fn is_json_format_name(name: &str, value: &str) -> bool {
    name == "default_format" && value.len() <= LONGEST_CLOSED_VALUE && value.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn check(name: &str, value: &str) -> Result<(), String> {
    if NAMES_AND_TOKENS.contains(&name) {
        return Ok(());
    }
    if !CLOSED_SETTINGS.contains(&name) && name != WAIT_FOR_ASYNC_INSERT_TIMEOUT {
        return Err("a setting isn't one qedact forwards, since it might change how the rows are read; docs/adapters/clickhouse.md lists those it does".to_string());
    }
    if is_closed_value(value) || is_json_format_name(name, value) {
        return Ok(());
    }
    Err(format!("the value of {name} isn't a number or a plain word"))
}

impl Parameters {
    pub fn read(target: &str) -> Result<Parameters, String> {
        let mut parameters = Parameters { query: String::new(), pairs: Vec::new() };
        for (name, value) in http::query_pairs(target).ok_or("the URL's parameters can't be decoded")? {
            if name == QUERY {
                if !parameters.query.is_empty() {
                    return Err("more than one query parameter".to_string());
                }
                parameters.query = value;
                continue;
            }
            if !CREDENTIALS.contains(&name.as_str()) {
                check(&name, &value)?;
            }
            if name != "role" && parameters.get(&name).is_some() {
                return Err("a parameter is given twice".to_string());
            }
            parameters.pairs.push((name, value));
        }
        Ok(parameters)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.pairs.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    pub fn override_with(&mut self, settings: &[(String, String)]) -> Result<(), String> {
        for (name, value) in settings {
            check(name, value)?;
            self.pairs.retain(|(known, _)| known != name);
            self.pairs.push((name.clone(), value.clone()));
        }
        Ok(())
    }

    pub fn names_and_tokens(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pairs.iter().filter(|(name, _)| NAMES_AND_TOKENS.contains(&name.as_str())).map(|(name, value)| (name.as_str(), value.as_str()))
    }

    pub fn database<'a>(&'a self, statement: &'a Statement, headers: &'a Headers) -> Option<&'a str> {
        statement.database.as_deref().or_else(|| self.get(DATABASE)).or_else(|| headers.get("X-ClickHouse-Database"))
    }

    pub fn for_insert(&self, query: &str, token: Option<&str>) -> String {
        let mut pairs = vec![(QUERY, query)];
        pairs.extend(self.pairs.iter().map(|(name, value)| (name.as_str(), value.as_str())));
        pairs.extend(token.map(|token| (INSERT_DEDUPLICATION_TOKEN, token)));
        http::query_string(&pairs)
    }

    pub fn for_lookup(&self, query: &str) -> String {
        let mut pairs = vec![(QUERY, query)];
        let is_kept = |name: &str| CREDENTIALS.contains(&name) || matches!(name, DATABASE | "role" | "quota_key");
        pairs.extend(self.pairs.iter().filter(|(name, _)| is_kept(name)).map(|(name, value)| (name.as_str(), value.as_str())));
        http::query_string(&pairs)
    }
}

pub fn forwarded_headers(headers: &Headers) -> Headers {
    let mut forwarded = Headers::new();
    for name in FORWARDED_HEADERS {
        if let Some(value) = headers.get(name) {
            forwarded.add(name, value);
        }
    }
    forwarded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_credentials_and_known_settings_and_refuses_the_rest() {
        let mut parameters = Parameters::read("/?query=INSERT&user=a&password=p%26w&async_insert=1&role=x&role=y&insert_deduplication_token=batch%207").unwrap();
        assert_eq!(parameters.query, "INSERT");
        assert_eq!(parameters.for_insert("Q", None), "?query=Q&user=a&password=p%26w&async_insert=1&role=x&role=y&insert_deduplication_token=batch%207");
        assert_eq!(parameters.for_lookup("D"), "?query=D&user=a&password=p%26w&role=x&role=y");
        parameters.override_with(&[("async_insert".to_string(), "0".to_string())]).unwrap();
        assert_eq!(parameters.get("async_insert"), Some("0"));
        assert!(parameters.override_with(&[("input_format".to_string(), "CSV".to_string())]).is_err());
        for refused in [
            "input_format=CSV",
            "format=CSV",
            "decompress=1",
            "compress=1",
            "param_a=1",
            "input_format_allow_errors_num=10",
            "log_comment=x",
            "async_insert=Ada%20Okafor",
            "async_insert=1&async_insert=0",
            "query=a&query=b",
            "a=%",
        ] {
            assert!(Parameters::read(&format!("/?{refused}")).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_refusal_does_not_repeat_what_was_sent() {
        for refused in ["patient_ada=1", "async_insert=Ada"] {
            let reason = Parameters::read(&format!("/?{refused}")).unwrap_err();
            assert!(!reason.to_lowercase().contains("ada "), "{reason}");
            assert!(!reason.contains("patient_ada") && !reason.contains("Ada"), "{reason}");
        }
    }
}

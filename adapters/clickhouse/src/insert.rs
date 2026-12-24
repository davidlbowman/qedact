use std::borrow::Cow;

use crypto::hmac::Hmac;
use crypto::sha2::Sha256;
use http::{Headers, Request};
use json::Value;
use service::incoming::{decoded_body, Refusal};

use crate::configuration::Settings;
use crate::parameters::{Parameters, DATABASE_HEADER, INSERT_DEDUPLICATION_TOKEN};
use crate::rows;
use crate::statement::{self, Statement};

const FORWARDED_HEADERS: [&str; 4] = ["Authorization", "X-ClickHouse-User", "X-ClickHouse-Key", DATABASE_HEADER];

pub fn refused(reason: impl Into<String>) -> Refusal {
    Refusal::new(400, "refused", reason)
}

pub struct Insert {
    pub statement: Statement,
    pub row_count: usize,
    parameters: Parameters,
    pub headers: Headers,
}

impl Insert {
    pub fn read(settings: &Settings, request: &Request) -> Result<(Insert, Vec<Value>), Refusal> {
        let mut parameters = Parameters::read(&request.target).map_err(refused)?;
        let body = decoded_body(request, settings.max_body)?;
        let body = std::str::from_utf8(&body).map_err(|_| refused("the body isn't UTF-8, so it isn't rows of JSON"))?;
        let text = if parameters.query.is_empty() { Cow::Borrowed(body) } else { Cow::Owned(format!("{}\n{body}", parameters.query)) };
        let (statement, rows) = statement::split(&text).map_err(refused)?;
        parameters.override_with(&statement.settings).map_err(refused)?;
        let rows = rows::parse(rows).map_err(|bad| refused(bad.reason()))?;
        Ok((Insert { statement, row_count: rows.len(), parameters, headers: request.headers.selected(&FORWARDED_HEADERS) }, rows))
    }

    pub fn names_as_members(&self) -> Value {
        let database = self.headers.get(DATABASE_HEADER);
        let names = self.statement.names().chain(database).chain(self.parameters.names_and_tokens().map(|(_, value)| value));
        Value::Object(names.map(|name| (name.to_string(), Value::Null)).collect())
    }

    pub fn names_of(&self, column: &str) -> Vec<String> {
        let table = format!("{}.{column}", self.statement.table);
        let mut names = vec![column.to_string()];
        names.extend(self.parameters.database(&self.statement, &self.headers).map(|database| format!("{database}.{table}")));
        names.push(table);
        names
    }

    pub fn target(&self, token: Option<&str>) -> String {
        format!("/{}", self.parameters.for_insert(&self.statement.canonical(), token))
    }

    pub fn lookup_target(&self) -> String {
        format!("/{}", self.parameters.for_lookup(&format!("DESCRIBE TABLE {} FORMAT JSONEachRow", self.statement.quoted_table())))
    }

    pub fn token_for_redacted_rows(&self, key: &[u8], rows: &[Value]) -> Option<String> {
        if self.parameters.get(INSERT_DEDUPLICATION_TOKEN).is_some_and(|token| !token.is_empty()) {
            return None;
        }
        Some(hex::encode(&Hmac::<Sha256>::mac(key, rows::written(rows).as_bytes())))
    }
}

use crypto::hmac::Hmac;
use crypto::sha2::Sha256;
use http::{Headers, Request};
use json::Value;
use service::incoming::decoded_body;

use crate::configuration::Settings;
use crate::parameters::{forwarded_headers, Parameters, INSERT_DEDUPLICATION_TOKEN};
use crate::rows;
use crate::statement::{self, Statement};

pub struct Refusal {
    pub status: u16,
    pub outcome: &'static str,
    pub reason: String,
}

pub fn invalid(reason: impl Into<String>) -> Refusal {
    Refusal { status: 400, outcome: "refused", reason: reason.into() }
}

pub struct Insert {
    pub statement: Statement,
    pub rows: Vec<Value>,
    parameters: Parameters,
    pub headers: Headers,
}

impl Insert {
    pub fn read(settings: &Settings, request: &Request) -> Result<Insert, Refusal> {
        let mut parameters = Parameters::read(&request.target).map_err(invalid)?;
        let body = decoded_body(request, settings.max_body)
            .map_err(|unreadable| Refusal { status: unreadable.status, outcome: unreadable.outcome, reason: unreadable.reason.to_string() })?;
        let body = String::from_utf8(body).map_err(|_| invalid("the body isn't UTF-8, so it isn't rows of JSON"))?;
        let text = if parameters.query.is_empty() { body } else { format!("{}\n{body}", parameters.query) };
        let (statement, rows) = statement::split(&text).map_err(invalid)?;
        parameters.override_with(&statement.settings).map_err(invalid)?;
        let rows = rows::parse(rows).map_err(|bad| invalid(bad.reason()))?;
        Ok(Insert { statement, rows, parameters, headers: forwarded_headers(&request.headers) })
    }

    pub fn names_as_members(&self) -> Value {
        let database = self.headers.get("X-ClickHouse-Database");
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

    pub fn token_for_redacted_rows(&self, key: &[u8]) -> Option<String> {
        if self.parameters.get(INSERT_DEDUPLICATION_TOKEN).is_some_and(|token| !token.is_empty()) {
            return None;
        }
        Some(hex::encode(&Hmac::<Sha256>::mac(key, rows::written(&self.rows).as_bytes())))
    }
}

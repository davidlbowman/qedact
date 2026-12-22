use std::time::Duration;

use http::{Client, Url};

const OFF: &str = "off";
const SMALLEST_KEY: usize = 16;

pub const USAGE: &str = "The ClickHouse adapter, a proxy for INSERTs over HTTP (off unless listening):
  QEDACT_CLICKHOUSE_LISTEN         the address to take INSERTs on, or off (off); TLS as for OTLP/HTTP
                                     when QEDACT_TLS_CERT and QEDACT_TLS_KEY are set
  QEDACT_CLICKHOUSE_UPSTREAM       ClickHouse's HTTP interface, as http(s)://host:8123 (required)
  QEDACT_CLICKHOUSE_TYPED_COLUMNS  what to do with a value found where the column's type holds no label,
                                     as in a Date: refuse the INSERT, or store null instead (refuse)
  QEDACT_CLICKHOUSE_KEEP_COLUMNS   columns of such types to forward as they are, reported as flagged,
                                     as table.column,column (none)
  QEDACT_CLICKHOUSE_KEY            hex, 16 bytes or more: the key deduplication tokens are derived from;
                                     set it if several qedacts serve one ClickHouse (random)
  QEDACT_CLICKHOUSE_THREADS        connections served at once (32)
  QEDACT_CLICKHOUSE_TIMEOUT        seconds to wait for ClickHouse (300)
  QEDACT_CLICKHOUSE_MAX_BODY_MIB   the largest INSERT, after decompression (64)";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TypedColumns {
    Refuse,
    Null,
}

pub struct Settings {
    pub listen: String,
    pub upstream: Client,
    pub typed_columns: TypedColumns,
    pub kept_columns: Vec<String>,
    pub key: Vec<u8>,
    pub threads: usize,
    pub max_body: usize,
}

fn typed_columns() -> Result<TypedColumns, String> {
    match settings::text_or("QEDACT_CLICKHOUSE_TYPED_COLUMNS", "refuse").as_str() {
        "refuse" => Ok(TypedColumns::Refuse),
        "null" => Ok(TypedColumns::Null),
        _ => Err("QEDACT_CLICKHOUSE_TYPED_COLUMNS must be refuse or null".to_string()),
    }
}

fn key() -> Result<Vec<u8>, String> {
    let Some(text) = settings::text("QEDACT_CLICKHOUSE_KEY") else {
        return Ok(crypto::rng::random_bytes(32));
    };
    let key = hex::decode(text.trim()).filter(|key| key.len() >= SMALLEST_KEY);
    key.ok_or_else(|| format!("QEDACT_CLICKHOUSE_KEY must be hex, {SMALLEST_KEY} bytes or more"))
}

impl Settings {
    pub fn from_environment() -> Result<Option<Settings>, String> {
        let listen = settings::text_or("QEDACT_CLICKHOUSE_LISTEN", OFF);
        if listen == OFF {
            return Ok(None);
        }
        let upstream = settings::text("QEDACT_CLICKHOUSE_UPSTREAM").ok_or("QEDACT_CLICKHOUSE_UPSTREAM is required when QEDACT_CLICKHOUSE_LISTEN is set")?;
        let upstream = Url::parse(&upstream).map_err(|error| format!("QEDACT_CLICKHOUSE_UPSTREAM: {error}"))?;
        if !matches!(upstream.path.as_str(), "" | "/") {
            return Err("QEDACT_CLICKHOUSE_UPSTREAM can't have a path".to_string());
        }
        let timeout = settings::seconds("QEDACT_CLICKHOUSE_TIMEOUT", Duration::from_secs(300))?;
        let kept_columns = settings::text_or("QEDACT_CLICKHOUSE_KEEP_COLUMNS", "");
        Ok(Some(Settings {
            listen,
            upstream: service::outgoing::client(&upstream, timeout, None, "QEDACT_CLICKHOUSE_UPSTREAM")?,
            typed_columns: typed_columns()?,
            kept_columns: kept_columns.split(',').map(str::trim).filter(|column| !column.is_empty()).map(str::to_string).collect(),
            key: key()?,
            threads: settings::number("QEDACT_CLICKHOUSE_THREADS", 32)?,
            max_body: settings::number::<usize>("QEDACT_CLICKHOUSE_MAX_BODY_MIB", 64)? << 20,
        }))
    }
}

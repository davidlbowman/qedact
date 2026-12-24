use std::time::Duration;

use http::Headers;
use service::listener::ServerTls;
use service::outgoing;

use crate::delivery::{Backoff, Limits};
use crate::upstream::Upstream;

pub enum QueueStorage {
    Memory,
    Disk { folder: String },
}

pub struct QueueSettings {
    pub storage: QueueStorage,
    pub limits: Limits,
    pub consumers: usize,
    pub backoff: Backoff,
}

pub struct Settings {
    pub upstream: Upstream,
    pub max_body: usize,
    pub queue: Option<QueueSettings>,
    pub listening: Listening,
}

pub struct Listening {
    pub http_listen: Option<String>,
    pub grpc_listen: Option<String>,
    pub tls: Option<ServerTls>,
    pub http_threads: usize,
    pub grpc_connections: usize,
}

pub const OFF: &str = "off";
const LISTEN_SETTINGS: [&str; 2] = ["QEDACT_LISTEN", "QEDACT_GRPC_LISTEN"];
const DEFAULT_QUEUE_FOLDER: &str = "/var/lib/qedact/queue";

impl Settings {
    pub fn from_environment(tls: Option<ServerTls>) -> Result<Option<Settings>, String> {
        let Some(upstream) = settings::text("QEDACT_UPSTREAM") else {
            return match LISTEN_SETTINGS.iter().find(|name| settings::text_or_off(name).is_some()) {
                Some(name) => Err(format!("{name} needs QEDACT_UPSTREAM; see qedact --help")),
                None => Ok(None),
            };
        };
        let upstream_url = outgoing::upstream_url(&upstream, "QEDACT_UPSTREAM")?;
        let timeout = settings::seconds("QEDACT_TIMEOUT", Duration::from_secs(30))?;
        let client_certificate = settings::pair("QEDACT_UPSTREAM_CERT", "QEDACT_UPSTREAM_KEY")?;
        let client = outgoing::client(&upstream_url, timeout, client_certificate, "QEDACT_UPSTREAM")?;
        Ok(Some(Settings {
            upstream: Upstream::new(client, &upstream_url, upstream_headers()?),
            max_body: settings::mebibytes("QEDACT_MAX_BODY_MIB", 64)?,
            queue: queue()?,
            listening: Listening {
                http_listen: address_or_off("QEDACT_LISTEN", "0.0.0.0:4318"),
                grpc_listen: address_or_off("QEDACT_GRPC_LISTEN", "0.0.0.0:4317"),
                tls,
                http_threads: settings::number("QEDACT_THREADS", 16)?,
                grpc_connections: settings::number("QEDACT_GRPC_CONNECTIONS", 64)?,
            },
        }))
    }
}

impl Listening {
    pub fn is_off(&self) -> bool {
        self.http_listen.is_none() && self.grpc_listen.is_none()
    }
}

fn address_or_off(name: &str, default: &str) -> Option<String> {
    let address = settings::text_or(name, default);
    (address != OFF).then_some(address)
}

fn queue() -> Result<Option<QueueSettings>, String> {
    let storage = match settings::text_or("QEDACT_QUEUE", "memory").as_str() {
        OFF => return Ok(None),
        "on" | "memory" => QueueStorage::Memory,
        "disk" => QueueStorage::Disk { folder: settings::text_or("QEDACT_QUEUE_DIR", DEFAULT_QUEUE_FOLDER) },
        _ => return Err("QEDACT_QUEUE must be memory, disk or off".to_string()),
    };
    let backoff = Backoff {
        initial: settings::seconds("QEDACT_RETRY_INITIAL", Duration::from_secs(5))?,
        max_interval: settings::seconds("QEDACT_RETRY_MAX_INTERVAL", Duration::from_secs(30))?,
        max_elapsed: settings::seconds_or_off("QEDACT_RETRY_MAX_ELAPSED", Some(Duration::from_secs(300)))?,
    };
    let requests = settings::number("QEDACT_QUEUE_SIZE", 1000)?;
    let mebibytes: u64 = settings::number("QEDACT_QUEUE_MAX_MIB", 1024)?;
    if requests == 0 || mebibytes == 0 {
        return Err("QEDACT_QUEUE_SIZE and QEDACT_QUEUE_MAX_MIB must be at least 1; set QEDACT_QUEUE=off for no queue".to_string());
    }
    let limits = Limits { requests, bytes: mebibytes << 20 };
    Ok(Some(QueueSettings { storage, limits, consumers: settings::number("QEDACT_QUEUE_CONSUMERS", 10)?, backoff }))
}

fn upstream_headers() -> Result<Headers, String> {
    let mut headers = Headers::new();
    for pair in settings::text_or("QEDACT_UPSTREAM_HEADERS", "").split(',').filter(|pair| !pair.trim().is_empty()) {
        let (name, value) = pair.split_once('=').ok_or("QEDACT_UPSTREAM_HEADERS takes k=v,k=v")?;
        headers.add(name.trim(), value.trim());
    }
    Ok(headers)
}

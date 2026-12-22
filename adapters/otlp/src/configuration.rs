use std::time::Duration;

use http::{Client, Headers, ServerConfig, Url};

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
    pub http_listen: String,
    pub grpc_listen: Option<String>,
    pub http_tls: Option<ServerConfig>,
    pub grpc_tls: Option<ServerConfig>,
    pub http_threads: usize,
    pub grpc_connections: usize,
}

const OFF: &str = "off";
const DEFAULT_QUEUE_FOLDER: &str = "/var/lib/qedact/queue";

impl Settings {
    pub fn from_environment() -> Result<Settings, String> {
        let upstream = settings::text("QEDACT_UPSTREAM").ok_or("QEDACT_UPSTREAM is required; see qedact --help")?;
        let upstream_url = Url::parse(&upstream).map_err(|error| format!("QEDACT_UPSTREAM: {error}"))?;
        let tls = match settings::pair("QEDACT_TLS_CERT", "QEDACT_TLS_KEY")? {
            None => None,
            Some((certificate, key)) => Some(ServerConfig::from_pem_files(&certificate, &key).map_err(|error| format!("QEDACT_TLS_CERT and QEDACT_TLS_KEY: {error}"))?),
        };
        let grpc_listen = settings::text_or("QEDACT_GRPC_LISTEN", "0.0.0.0:4317");
        Ok(Settings {
            upstream: Upstream::new(upstream_client(&upstream_url)?, &upstream_url, upstream_headers()?),
            max_body: settings::number::<usize>("QEDACT_MAX_BODY_MIB", 64)? << 20,
            queue: queue()?,
            listening: Listening {
                http_listen: settings::text_or("QEDACT_LISTEN", "0.0.0.0:4318"),
                grpc_listen: (grpc_listen != OFF).then_some(grpc_listen),
                http_tls: tls.clone().map(|config| with_alpn(config, b"http/1.1")),
                grpc_tls: tls.map(|config| with_alpn(config, b"h2")),
                http_threads: settings::number("QEDACT_THREADS", 16)?,
                grpc_connections: settings::number("QEDACT_GRPC_CONNECTIONS", 64)?,
            },
        })
    }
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

fn with_alpn(mut config: ServerConfig, protocol: &[u8]) -> ServerConfig {
    config.alpn = vec![protocol.to_vec()];
    config
}

fn upstream_client(url: &Url) -> Result<Client, String> {
    let timeout = settings::seconds("QEDACT_TIMEOUT", Duration::from_secs(30))?;
    if !url.https {
        return Ok(Client::new(url, timeout));
    }
    let tls_settings = http::TlsSettings {
        ca_file: Some(settings::text_or("QEDACT_CA_FILE", http::DEFAULT_CA_FILE)),
        client_certificate: settings::pair("QEDACT_UPSTREAM_CERT", "QEDACT_UPSTREAM_KEY")?,
        server_name: None,
        alpn: Vec::new(),
    };
    Client::with_tls(url, timeout, &tls_settings).map_err(|error| format!("QEDACT_UPSTREAM: {error}"))
}

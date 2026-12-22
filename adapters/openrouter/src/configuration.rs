use std::time::Duration;

use http::{Client, Url};
use prompt_redaction::stand_ins::StandInKey;

pub const DEFAULT_UPSTREAM: &str = "https://openrouter.ai/api/v1";
const OFF: &str = "off";

pub struct Settings {
    pub listen: String,
    pub upstream: Url,
    pub client: Client,
    pub threads: usize,
    pub max_body: usize,
    pub stand_in_key: StandInKey,
    pub key_is_generated: bool,
}

impl Settings {
    pub fn from_environment() -> Result<Option<Settings>, String> {
        let listen = settings::text_or("QEDACT_PROMPT_LISTEN", OFF);
        if listen == OFF {
            return Ok(None);
        }
        let upstream = settings::text_or("QEDACT_PROMPT_UPSTREAM", DEFAULT_UPSTREAM);
        let upstream = Url::parse(upstream.trim_end_matches('/')).map_err(|error| format!("QEDACT_PROMPT_UPSTREAM: {error}"))?;
        let (stand_in_key, key_is_generated) = match settings::text("QEDACT_PROMPT_KEY") {
            Some(hex) => (StandInKey::from_hex(&hex).map_err(|error| format!("QEDACT_PROMPT_KEY: {error}"))?, false),
            None => (StandInKey::generate(), true),
        };
        Ok(Some(Settings {
            listen,
            client: upstream_client(&upstream)?,
            upstream,
            threads: settings::number("QEDACT_PROMPT_THREADS", 32)?,
            max_body: settings::number::<usize>("QEDACT_PROMPT_MAX_BODY_MIB", 32)? << 20,
            stand_in_key,
            key_is_generated,
        }))
    }
}

fn upstream_client(url: &Url) -> Result<Client, String> {
    let timeout = settings::seconds("QEDACT_PROMPT_TIMEOUT", Duration::from_secs(300))?;
    if !url.https {
        return Ok(Client::new(url, timeout));
    }
    let tls_settings = http::TlsSettings {
        ca_file: Some(settings::text_or("QEDACT_CA_FILE", http::DEFAULT_CA_FILE)),
        client_certificate: None,
        server_name: None,
        alpn: Vec::new(),
    };
    Client::with_tls(url, timeout, &tls_settings).map_err(|error| format!("QEDACT_PROMPT_UPSTREAM: {error}"))
}

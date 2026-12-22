use prompt_redaction::stand_ins::StandInKey;

const OFF: &str = "off";

pub const USAGE: &str = "The JSON scan API, POST /v1/scan (off unless listening):
  QEDACT_JSON_LISTEN         the address to take documents on, or off (off); TLS as for OTLP/HTTP
                               when QEDACT_TLS_CERT and QEDACT_TLS_KEY are set
  QEDACT_JSON_TOKEN          a token callers must send, as Authorization: Bearer TOKEN (none asked)
  QEDACT_JSON_KEY            hex, 16 bytes or more: the key stand-ins are derived from; without it,
                               requests for stand-ins are refused (none)
  QEDACT_JSON_THREADS        connections served at once (16)
  QEDACT_JSON_MAX_BODY_MIB   the largest request, after decompression (16)";

pub struct Settings {
    pub listen: String,
    pub token: Option<String>,
    pub stand_in_key: Option<StandInKey>,
    pub threads: usize,
    pub max_body: usize,
}

impl Settings {
    pub fn from_environment() -> Result<Option<Settings>, String> {
        let listen = settings::text_or("QEDACT_JSON_LISTEN", OFF);
        if listen == OFF {
            return Ok(None);
        }
        let stand_in_key = match settings::text("QEDACT_JSON_KEY") {
            Some(hex) => Some(StandInKey::from_hex(&hex).map_err(|error| format!("QEDACT_JSON_KEY: {error}"))?),
            None => None,
        };
        Ok(Some(Settings {
            listen,
            token: settings::text("QEDACT_JSON_TOKEN"),
            stand_in_key,
            threads: settings::number("QEDACT_JSON_THREADS", 16)?,
            max_body: settings::number::<usize>("QEDACT_JSON_MAX_BODY_MIB", 16)? << 20,
        }))
    }
}

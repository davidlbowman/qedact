use std::time::Duration;

use http::{Client, Url};
use prompt_format::Format;
use prompt_redaction::stand_ins::StandInKey;

const OFF: &str = "off";

pub struct Settings {
    pub format: Format,
    pub listen: String,
    pub upstream: Url,
    pub client: Client,
    pub threads: usize,
    pub max_body: usize,
    pub stand_in_key: StandInKey,
    pub key_is_generated: bool,
}

impl Settings {
    pub fn from_environment(formats: Vec<Format>) -> Result<Option<Settings>, String> {
        let listen = settings::text_or("QEDACT_PROMPT_LISTEN", OFF);
        if listen == OFF {
            return Ok(None);
        }
        let format = chosen_format(formats, settings::text("QEDACT_PROMPT_FORMAT").as_deref())?;
        let upstream = settings::text_or("QEDACT_PROMPT_UPSTREAM", format.default_upstream);
        let upstream = Url::parse(upstream.trim_end_matches('/')).map_err(|error| format!("QEDACT_PROMPT_UPSTREAM: {error}"))?;
        let (stand_in_key, key_is_generated) = match settings::text("QEDACT_PROMPT_KEY") {
            Some(hex) => (StandInKey::from_hex(&hex).map_err(|error| format!("QEDACT_PROMPT_KEY: {error}"))?, false),
            None => (StandInKey::generate(), true),
        };
        Ok(Some(Settings {
            format,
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

fn names(formats: &[Format]) -> String {
    formats.iter().map(|format| format.name).collect::<Vec<&str>>().join(" or ")
}

fn chosen_format(formats: Vec<Format>, name: Option<&str>) -> Result<Format, String> {
    let known = names(&formats);
    let chosen = formats.into_iter().find(|format| name.map_or(true, |name| format.name == name));
    let format = chosen.ok_or_else(|| format!("QEDACT_PROMPT_FORMAT must be {known}"))?;
    match format.problems().first() {
        Some(problem) => Err(format!("the prompt format {}: {problem}", format.name)),
        None => Ok(format),
    }
}

pub fn usage(formats: &[Format]) -> String {
    let default_format = formats.first().map_or("none", |format| format.name);
    let default_upstream = formats.first().map_or("none", |format| format.default_upstream);
    format!(
        "The prompt adapter, a proxy in front of an AI provider (off unless listening):
  QEDACT_PROMPT_LISTEN       the address to take requests on, or off (off); TLS as for OTLP/HTTP
                               when QEDACT_TLS_CERT and QEDACT_TLS_KEY are set
  QEDACT_PROMPT_FORMAT       the API it speaks: {} ({default_format})
  QEDACT_PROMPT_UPSTREAM     the provider's API base (the format's own, as {default_upstream})
  QEDACT_PROMPT_KEY          hex, 16 bytes or more: the key stand-ins are derived from, so the same
                               value gets the same stand-in on every turn (a new key each start)
  QEDACT_PROMPT_THREADS      connections served at once (32)
  QEDACT_PROMPT_TIMEOUT      seconds to wait on each read from the provider (300)
  QEDACT_PROMPT_MAX_BODY_MIB the largest request (32)",
        names(formats)
    )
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

#[cfg(test)]
mod tests {
    use prompt_format::{CallerHeaders, Refusal, ReplyFormat, RequestFormat, Route};

    use super::*;

    fn message_only(refusal: &Refusal) -> json::Value {
        json::Value::String(refusal.message.to_string())
    }

    fn format_named(name: &'static str, exempt_paths: &'static [&'static str]) -> Format {
        Format {
            name,
            default_upstream: "http://localhost",
            scanned_routes: &[Route { paths: &["/ask"], upstream_path: "/ask" }],
            passed_routes: &[],
            headers: CallerHeaders::NONE,
            request: RequestFormat { exempt_paths, ..RequestFormat::SCANNED_WHOLE },
            reply: ReplyFormat::NEVER_STREAMED,
            error_body: message_only,
        }
    }

    #[test]
    fn chooses_the_named_format_or_the_first_and_refuses_unknown_and_mistaken_ones() {
        let chosen = |name| chosen_format(vec![format_named("first", &[]), format_named("second", &[]), format_named("mistaken", &["model"])], name);
        assert_eq!(chosen(None).ok().map(|format| format.name), Some("first"));
        assert_eq!(chosen(Some("second")).ok().map(|format| format.name), Some("second"));
        assert!(chosen(Some("third")).is_err_and(|error| error.contains("first or second or mistaken")));
        assert!(chosen(Some("mistaken")).is_err_and(|error| error.contains("exempt_paths")));
    }
}

use std::time::Duration;

use http::{Client, Headers, Response, TlsSettings, Url};

pub fn upstream_url(address: &str, setting: &str) -> Result<Url, String> {
    Url::parse(address).map_err(|error| format!("{setting}: {error}"))
}

pub fn client(url: &Url, timeout: Duration, client_certificate: Option<(String, String)>, setting: &str) -> Result<Client, String> {
    if !url.https {
        return Ok(Client::new(url, timeout));
    }
    let tls_settings = TlsSettings {
        ca_file: Some(settings::text_or("QEDACT_CA_FILE", http::DEFAULT_CA_FILE)),
        client_certificate,
        server_name: None,
        alpn: Vec::new(),
    };
    Client::with_tls(url, timeout, &tls_settings).map_err(|error| format!("{setting}: {error}"))
}

pub fn pass_back(status: u16, headers: &Headers, default_content_type: &str, body: Vec<u8>) -> Response {
    let mut response = Response::new(status, headers.get("Content-Type").unwrap_or(default_content_type), body);
    if let Some(retry_after) = headers.get("Retry-After") {
        response.headers.add("Retry-After", retry_after);
    }
    response
}

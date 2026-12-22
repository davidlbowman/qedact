use std::time::Duration;

use http::{Client, TlsSettings, Url};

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

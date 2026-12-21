//! A client for one origin, which keeps idle connections for the next request. `http://` is
//! plain TCP and `https://` is TLS 1.3, by `io/tls`.

use std::io::{self, BufReader};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::message::{invalid, read_body, read_headers, read_line, write_message, Headers, Response};
use crate::stream::Stream;
use tls::{CertifiedKey, ClientConfig, RootStore, TlsStream};

/// Where `Client::new` finds trust anchors for `https://`.
pub const DEFAULT_CA_FILE: &str = "/etc/ssl/certs/ca-certificates.crt";

/// An `http://` or `https://` URL: the host and port, and the path with any query.
#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub host: String,
    pub port: u16,
    pub path: String,
    /// Whether it is `https://`.
    pub https: bool,
}

impl Url {
    pub fn parse(text: &str) -> Result<Url, String> {
        let (rest, https) = if let Some(rest) = text.strip_prefix("http://") {
            (rest, false)
        } else if let Some(rest) = text.strip_prefix("https://") {
            (rest, true)
        } else {
            return Err(format!("{text}: only http:// and https:// URLs are supported"));
        };
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let (host, port) = match authority.rfind(':') {
            Some(i) if !authority.ends_with(']') => {
                let Some(port) = crate::message::parse_decimal(&authority[i + 1..]).filter(|p| *p > 0 && *p < 65536) else {
                    return Err(format!("{text}: bad port"));
                };
                (&authority[..i], port as u16)
            }
            _ => (authority, if https { 443 } else { 80 }),
        };
        if host.is_empty() {
            return Err(format!("{text}: no host"));
        }
        let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
        Ok(Url { host, port, path: path.to_string(), https })
    }

    /// This URL with `path` in place of its own.
    pub fn with_path(&self, path: &str) -> Url {
        Url { host: self.host.clone(), port: self.port, path: path.to_string(), https: self.https }
    }
}

/// How an `https://` client trusts its server and shows itself.
#[derive(Clone, Debug, Default)]
pub struct TlsSettings {
    /// PEM trust anchors; `DEFAULT_CA_FILE` if `None`.
    pub ca_file: Option<String>,
    /// A PEM certificate chain and its PEM private key (EC P-256 or Ed25519), presented if the
    /// server asks (mTLS).
    pub client_cert: Option<(String, String)>,
    /// The name sent by SNI and checked against the certificate; the URL's host if `None`.
    pub server_name: Option<String>,
    /// ALPN protocols to offer; `http/1.1` if empty.
    pub alpn: Vec<Vec<u8>>,
}

impl TlsSettings {
    pub fn client_config(&self) -> Result<ClientConfig, String> {
        let path = self.ca_file.as_deref().unwrap_or(DEFAULT_CA_FILE);
        let mut config = ClientConfig::new(Arc::new(RootStore::from_pem_file(path).map_err(|e| e.to_string())?));
        if let Some((chain, key)) = &self.client_cert {
            config.client_certificate = Some(CertifiedKey::from_pem_files(chain, key).map_err(|e| e.to_string())?);
        }
        config.alpn = if self.alpn.is_empty() { vec![b"http/1.1".to_vec()] } else { self.alpn.clone() };
        Ok(config)
    }
}

/// The default trust, loaded once per process.
fn default_tls() -> Result<Arc<ClientConfig>, String> {
    static CELL: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CELL.get_or_init(|| TlsSettings::default().client_config().map(Arc::new)).clone()
}

struct Connection {
    reader: BufReader<Stream>,
}

/// Sends requests to one host and port.
pub struct Client {
    host: String,
    port: u16,
    timeout: Duration,
    body_limit: usize,
    /// For `https://`: the configuration, or why there is none, and the name to verify.
    tls: Option<(Result<Arc<ClientConfig>, String>, String)>,
    idle: Mutex<Vec<Connection>>,
}

impl Client {
    /// A client for `url`'s origin. For `https://`, the server is checked against
    /// `DEFAULT_CA_FILE`; if that can't be read, each request fails with the reason.
    pub fn new(url: &Url, timeout: Duration) -> Client {
        let tls = if url.https { Some((default_tls(), url.host.clone())) } else { None };
        Client { host: url.host.clone(), port: url.port, timeout, body_limit: 64 * 1024 * 1024, tls, idle: Mutex::new(Vec::new()) }
    }

    /// A client for an `https://` URL with its own TLS settings.
    pub fn with_tls(url: &Url, timeout: Duration, settings: &TlsSettings) -> Result<Client, String> {
        if !url.https {
            return Err(format!("{}: TLS settings need an https:// URL", url.host));
        }
        let config = settings.client_config()?;
        let name = settings.server_name.clone().unwrap_or_else(|| url.host.clone());
        Ok(Client::with_config(url, timeout, Arc::new(config), &name))
    }

    /// A client for an `https://` URL with a ready configuration, checking the server against
    /// `server_name`.
    pub fn with_config(url: &Url, timeout: Duration, config: Arc<ClientConfig>, server_name: &str) -> Client {
        Client {
            host: url.host.clone(),
            port: url.port,
            timeout,
            body_limit: 64 * 1024 * 1024,
            tls: Some((Ok(config), server_name.to_string())),
            idle: Mutex::new(Vec::new()),
        }
    }

    /// Sends one request and reads the response. A kept connection that the server has closed
    /// meanwhile is tried once more on a new one, for a request that is safe to repeat.
    pub fn send(&self, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<Response> {
        let kept = self.idle.lock().unwrap().pop();
        if let Some(mut connection) = kept {
            match self.exchange(&mut connection, method, path, headers, body) {
                Ok((response, reusable)) => {
                    if reusable {
                        self.idle.lock().unwrap().push(connection);
                    }
                    return Ok(response);
                }
                Err(_) => {}
            }
        }
        let mut connection = self.connect()?;
        let (response, reusable) = self.exchange(&mut connection, method, path, headers, body)?;
        if reusable {
            let mut idle = self.idle.lock().unwrap();
            if idle.len() < 64 {
                idle.push(connection);
            }
        }
        Ok(response)
    }

    fn connect(&self) -> io::Result<Connection> {
        let stream = TcpStream::connect((self.host.as_str(), self.port))?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;
        stream.set_nodelay(true)?;
        let stream = match &self.tls {
            None => Stream::Plain(stream),
            Some((Err(why), _)) => return Err(io::Error::new(io::ErrorKind::InvalidInput, why.clone())),
            Some((Ok(config), name)) => Stream::Tls(Box::new(TlsStream::connect(stream, name, config).map_err(io::Error::from)?)),
        };
        Ok(Connection { reader: BufReader::new(stream) })
    }

    fn exchange(&self, c: &mut Connection, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<(Response, bool)> {
        // As before for http://; https:// leaves out its default port, as browsers do.
        let mut head = if self.tls.is_some() && self.port == 443 {
            format!("{method} {path} HTTP/1.1\r\nHost: {}\r\n", host_header(&self.host))
        } else {
            format!("{method} {path} HTTP/1.1\r\nHost: {}:{}\r\n", host_header(&self.host), self.port)
        };
        if headers.get("User-Agent").is_none() {
            head.push_str("User-Agent: qedact\r\n");
        }
        write_message(c.reader.get_mut(), head, headers, body)?;
        loop {
            let mut room = 64 * 1024;
            let Some(line) = read_line(&mut c.reader, &mut room)? else {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed".to_string()));
            };
            let mut parts = line.splitn(3, ' ');
            let (Some(version), Some(code)) = (parts.next(), parts.next()) else {
                return Err(invalid("bad status line"));
            };
            if !version.starts_with("HTTP/1.") {
                return Err(invalid("bad status line"));
            }
            let Some(status) = crate::message::parse_decimal(code).filter(|s| *s >= 100 && *s < 600) else {
                return Err(invalid("bad status code"));
            };
            let response_headers = read_headers(&mut c.reader, &mut room)?;
            if status < 200 {
                continue;
            }
            let framed = response_headers.get("Content-Length").is_some() || response_headers.get("Transfer-Encoding").is_some();
            let no_body = method == "HEAD" || status == 204 || status == 304;
            let body = if no_body { Vec::new() } else { read_body(&mut c.reader, &response_headers, self.body_limit, true)? };
            let reusable = (framed || no_body) && !response_headers.has_token("Connection", "close") && version == "HTTP/1.1";
            return Ok((Response { status: status as u16, headers: response_headers, body }, reusable));
        }
    }
}

/// A host as the Host header writes it: an IPv6 address in brackets.
fn host_header(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

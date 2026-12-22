use std::io::{self, BufReader};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::message::{
    body_framing, invalid, parse_decimal, read_body, read_headers, read_line, read_piece, write_message, BodyFraming, Headers, Response, DEFAULT_MAX_BODY, DEFAULT_MAX_HEAD,
};
use crate::stream::Stream;
use tls::{CertifiedKey, ClientConfig, RootStore, TlsStream};

pub const DEFAULT_CA_FILE: &str = "/etc/ssl/certs/ca-certificates.crt";
const MAX_IDLE_CONNECTIONS: usize = 64;
const HTTP_PORT: u16 = 80;
const HTTPS_PORT: u16 = 443;

#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub host: String,
    pub port: u16,
    pub path: String,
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
            Some(path_start) => (&rest[..path_start], &rest[path_start..]),
            None => (rest, "/"),
        };
        let (host, port) = match authority.rfind(':') {
            Some(colon) if !authority.ends_with(']') => {
                let Some(port) = parse_decimal(&authority[colon + 1..]).filter(|port| *port > 0 && *port <= u16::MAX as usize) else {
                    return Err(format!("{text}: bad port"));
                };
                (&authority[..colon], port as u16)
            }
            _ => (authority, if https { HTTPS_PORT } else { HTTP_PORT }),
        };
        if host.is_empty() {
            return Err(format!("{text}: no host"));
        }
        let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
        Ok(Url { host, port, path: path.to_string(), https })
    }

    pub fn with_path(&self, path: &str) -> Url {
        Url { path: path.to_string(), ..self.clone() }
    }

    fn is_default_port(&self) -> bool {
        self.port == if self.https { HTTPS_PORT } else { HTTP_PORT }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TlsSettings {
    pub ca_file: Option<String>,
    pub client_certificate: Option<(String, String)>,
    pub server_name: Option<String>,
    pub alpn: Vec<Vec<u8>>,
}

impl TlsSettings {
    pub fn client_config(&self) -> Result<ClientConfig, String> {
        let path = self.ca_file.as_deref().unwrap_or(DEFAULT_CA_FILE);
        let mut config = ClientConfig::new(Arc::new(RootStore::from_pem_file(path).map_err(|error| error.to_string())?));
        if let Some((chain, key)) = &self.client_certificate {
            config.client_certificate = Some(CertifiedKey::from_pem_files(chain, key).map_err(|error| error.to_string())?);
        }
        config.alpn = if self.alpn.is_empty() { vec![b"http/1.1".to_vec()] } else { self.alpn.clone() };
        Ok(config)
    }
}

fn default_tls_config() -> Result<Arc<ClientConfig>, String> {
    static LOADED: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    LOADED.get_or_init(|| TlsSettings::default().client_config().map(Arc::new)).clone()
}

struct Connection {
    reader: BufReader<Stream>,
}

struct TlsTarget {
    config: Result<Arc<ClientConfig>, String>,
    server_name: String,
}

pub struct Client {
    url: Url,
    timeout: Duration,
    max_body: usize,
    tls: Option<TlsTarget>,
    idle: Mutex<Vec<Connection>>,
}

impl Client {
    fn with_target(url: &Url, timeout: Duration, tls: Option<TlsTarget>) -> Client {
        Client { url: url.with_path("/"), timeout, max_body: DEFAULT_MAX_BODY, tls, idle: Mutex::new(Vec::new()) }
    }

    pub fn new(url: &Url, timeout: Duration) -> Client {
        let tls = url.https.then(|| TlsTarget { config: default_tls_config(), server_name: url.host.clone() });
        Client::with_target(url, timeout, tls)
    }

    pub fn with_tls(url: &Url, timeout: Duration, settings: &TlsSettings) -> Result<Client, String> {
        if !url.https {
            return Err(format!("{}: TLS settings need an https:// URL", url.host));
        }
        let config = settings.client_config()?;
        let server_name = settings.server_name.clone().unwrap_or_else(|| url.host.clone());
        Ok(Client::with_config(url, timeout, Arc::new(config), &server_name))
    }

    pub(crate) fn with_config(url: &Url, timeout: Duration, config: Arc<ClientConfig>, server_name: &str) -> Client {
        Client::with_target(url, timeout, Some(TlsTarget { config: Ok(config), server_name: server_name.to_string() }))
    }

    pub fn send(&self, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<Response> {
        let kept = self.idle.lock().unwrap().pop();
        if let Some(mut connection) = kept {
            if let Ok((response, reusable)) = self.exchange(&mut connection, method, path, headers, body) {
                if reusable {
                    self.idle.lock().unwrap().push(connection);
                }
                return Ok(response);
            }
        }
        let mut connection = self.connect()?;
        let (response, reusable) = self.exchange(&mut connection, method, path, headers, body)?;
        if reusable {
            let mut idle = self.idle.lock().unwrap();
            if idle.len() < MAX_IDLE_CONNECTIONS {
                idle.push(connection);
            }
        }
        Ok(response)
    }

    fn connect(&self) -> io::Result<Connection> {
        let tcp = TcpStream::connect((self.url.host.as_str(), self.url.port))?;
        tcp.set_read_timeout(Some(self.timeout))?;
        tcp.set_write_timeout(Some(self.timeout))?;
        tcp.set_nodelay(true)?;
        let stream = match &self.tls {
            None => Stream::Plain(tcp),
            Some(TlsTarget { config: Err(why), .. }) => return Err(io::Error::new(io::ErrorKind::InvalidInput, why.clone())),
            Some(TlsTarget { config: Ok(config), server_name }) => Stream::Tls(Box::new(TlsStream::connect(tcp, server_name, config).map_err(io::Error::from)?)),
        };
        Ok(Connection { reader: BufReader::new(stream) })
    }

    fn host_header(&self) -> String {
        let host = if self.url.host.contains(':') { format!("[{}]", self.url.host) } else { self.url.host.clone() };
        if self.tls.is_some() && self.url.is_default_port() {
            host
        } else {
            format!("{host}:{}", self.url.port)
        }
    }

    fn write_request(&self, connection: &mut Connection, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<()> {
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\n", self.host_header());
        if headers.get("User-Agent").is_none() {
            head.push_str("User-Agent: qedact\r\n");
        }
        write_message(connection.reader.get_mut(), head, headers, body)
    }

    fn exchange(&self, connection: &mut Connection, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<(Response, bool)> {
        self.write_request(connection, method, path, headers, body)?;
        let head = read_final_head(&mut connection.reader)?;
        let is_framed = head.headers.get("Content-Length").is_some() || head.headers.get("Transfer-Encoding").is_some();
        let has_no_body = has_no_body(method, head.status);
        let body = if has_no_body { Vec::new() } else { read_body(&mut connection.reader, &head.headers, self.max_body, true)? };
        let reusable = (is_framed || has_no_body) && !head.headers.has_token("Connection", "close") && head.is_http_1_1;
        Ok((Response { status: head.status, headers: head.headers, body }, reusable))
    }

    pub fn open(&self, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<StreamedResponse> {
        let mut connection = self.connect()?;
        self.write_request(&mut connection, method, path, headers, body)?;
        let head = read_final_head(&mut connection.reader)?;
        let framing = body_framing(&head.headers, has_no_body(method, head.status))?;
        Ok(StreamedResponse { status: head.status, headers: head.headers, body: BodyStream { reader: connection.reader, framing } })
    }
}

pub struct StreamedResponse {
    pub status: u16,
    pub headers: Headers,
    pub body: BodyStream,
}

pub struct BodyStream {
    reader: BufReader<Stream>,
    framing: BodyFraming,
}

impl BodyStream {
    pub fn next_piece(&mut self) -> io::Result<Option<Vec<u8>>> {
        read_piece(&mut self.reader, &mut self.framing)
    }

    pub fn read_to_end(&mut self, max_body: usize) -> io::Result<Vec<u8>> {
        let mut body = Vec::new();
        while let Some(piece) = self.next_piece()? {
            if body.len() + piece.len() > max_body {
                return Err(io::Error::new(io::ErrorKind::OutOfMemory, "body too large".to_string()));
            }
            body.extend_from_slice(&piece);
        }
        Ok(body)
    }
}

impl Drop for BodyStream {
    fn drop(&mut self) {
        self.reader.get_mut().close();
    }
}

struct ResponseHead {
    status: u16,
    headers: Headers,
    is_http_1_1: bool,
}

fn has_no_body(method: &str, status: u16) -> bool {
    method == "HEAD" || status == 204 || status == 304
}

fn read_final_head(reader: &mut BufReader<Stream>) -> io::Result<ResponseHead> {
    loop {
        let mut remaining_head = DEFAULT_MAX_HEAD;
        let Some(status_line) = read_line(reader, &mut remaining_head)? else {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed".to_string()));
        };
        let mut parts = status_line.splitn(3, ' ');
        let (Some(version), Some(code)) = (parts.next(), parts.next()) else {
            return Err(invalid("bad status line"));
        };
        if !version.starts_with("HTTP/1.") {
            return Err(invalid("bad status line"));
        }
        let Some(status) = parse_decimal(code).filter(|status| (100..600).contains(status)) else {
            return Err(invalid("bad status code"));
        };
        let headers = read_headers(reader, &mut remaining_head)?;
        let is_interim = status < 200;
        if !is_interim {
            return Ok(ResponseHead { status: status as u16, headers, is_http_1_1: version == "HTTP/1.1" });
        }
    }
}

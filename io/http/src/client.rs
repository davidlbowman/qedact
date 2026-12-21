//! A client for one origin, which keeps idle connections for the next request.

use std::io::{self, BufReader};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;

use crate::message::{invalid, read_body, read_headers, read_line, write_message, Headers, Response};

/// An `http://` URL: the host and port, and the path with any query.
#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    pub fn parse(text: &str) -> Result<Url, String> {
        let Some(rest) = text.strip_prefix("http://") else {
            return Err(format!("{text}: only http:// URLs are supported"));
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
            _ => (authority, 80),
        };
        if host.is_empty() {
            return Err(format!("{text}: no host"));
        }
        let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
        Ok(Url { host, port, path: path.to_string() })
    }

    /// This URL with `path` in place of its own.
    pub fn with_path(&self, path: &str) -> Url {
        Url { host: self.host.clone(), port: self.port, path: path.to_string() }
    }
}

struct Connection {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

/// Sends requests to one host and port.
pub struct Client {
    host: String,
    port: u16,
    timeout: Duration,
    body_limit: usize,
    idle: Mutex<Vec<Connection>>,
}

impl Client {
    pub fn new(url: &Url, timeout: Duration) -> Client {
        Client { host: url.host.clone(), port: url.port, timeout, body_limit: 64 * 1024 * 1024, idle: Mutex::new(Vec::new()) }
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
        let writer = stream.try_clone()?;
        Ok(Connection { writer, reader: BufReader::new(stream) })
    }

    fn exchange(&self, c: &mut Connection, method: &str, path: &str, headers: &Headers, body: &[u8]) -> io::Result<(Response, bool)> {
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {}:{}\r\n", self.host, self.port);
        if headers.get("User-Agent").is_none() {
            head.push_str("User-Agent: qedact\r\n");
        }
        write_message(&mut c.writer, head, headers, body)?;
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

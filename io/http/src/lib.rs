//! HTTP/1.1, as RFC 9112 has it, for a service that takes and sends request bodies: a threaded
//! server with keep-alive, and a client that reuses its connections. Both speak plain HTTP or
//! HTTPS, with TLS 1.3 from `io/tls`: the client by an `https://` URL, the server by
//! `serve_tls`.

mod client;
mod message;
mod server;
mod stream;

pub use client::{Client, TlsSettings, Url, DEFAULT_CA_FILE};
pub use message::{Headers, Limits, Request, Response};
pub use server::{serve, serve_tls, serve_with};
pub use stream::Stream;
/// The TLS configuration types, for `Client::with_config` and `serve_tls`.
pub use tls::{CertifiedKey, ClientConfig, RootStore, ServerConfig};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    #[test]
    fn parses_urls() {
        let u = Url::parse("http://lgtm:4318/v1/logs").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("lgtm", 4318, "/v1/logs"));
        let u = Url::parse("http://loki").unwrap();
        assert_eq!((u.port, u.path.as_str()), (80, "/"));
        let u = Url::parse("http://[::1]:99/x").unwrap();
        assert_eq!((u.host.as_str(), u.port), ("::1", 99));
        assert!(!u.https);
        let u = Url::parse("https://x").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.https), ("x", 443, true));
        assert_eq!(Url::parse("https://x:8443/a").unwrap().with_path("/b"), Url { host: "x".to_string(), port: 8443, path: "/b".to_string(), https: true });
        assert!(Url::parse("ftp://x").is_err());
        assert!(Url::parse("http://x:0").is_err());
    }

    /// A TLS server and a client of it, with the test PKI of `io/tls`.
    #[test]
    fn serves_https() {
        use std::sync::Arc;
        let mut roots = RootStore::new();
        roots.add_pem(include_str!("testdata/root.pem")).unwrap();
        let chain = tls::pem::certificates(include_str!("testdata/chain.pem")).unwrap();
        let key = tls::SigningKey::from_pem(include_str!("testdata/leaf.key.pem")).unwrap();
        let config = ServerConfig::new(CertifiedKey { chain, key });
        std::thread::spawn(move || {
            serve_tls("127.0.0.1:19281", 2, Limits::default(), std::time::Duration::from_secs(10), &config, |request| {
                Response::text(200, &format!("{} {} {}", request.method, request.target, request.body.len()))
            })
        });
        let url = Url::parse("https://127.0.0.1:19281/x").unwrap();
        let client = Client::with_config(&url, std::time::Duration::from_secs(10), Arc::new(ClientConfig::new(Arc::new(roots.clone()))), "localhost");
        let mut response = None;
        for _ in 0..50 {
            match client.send("POST", "/v1/traces", &Headers::new(), b"abc") {
                Ok(r) => {
                    response = Some(r);
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
        let response = response.expect("no response from the TLS server");
        assert_eq!((response.status, response.body), (200, b"POST /v1/traces 3".to_vec()));
        // The kept connection serves the next request too.
        let response = client.send("GET", "/again", &Headers::new(), b"").unwrap();
        assert_eq!(response.body, b"GET /again 0".to_vec());
        // A client that checks for another name refuses the server.
        let other = Client::with_config(&url, std::time::Duration::from_secs(10), Arc::new(ClientConfig::new(Arc::new(roots))), "example.com");
        assert!(other.send("GET", "/", &Headers::new(), b"").is_err());
        // And a plain client gets nothing from a TLS port.
        let plain = Client::new(&Url::parse("http://127.0.0.1:19281").unwrap(), std::time::Duration::from_secs(5));
        assert!(plain.send("GET", "/", &Headers::new(), b"").is_err());
    }

    #[test]
    fn reads_bodies() {
        let mut h = Headers::new();
        h.add("transfer-encoding", "chunked");
        let mut r = BufReader::new(Cursor::new(b"4\r\nWiki\r\n5;x=1\r\npedia\r\n0\r\nT: 1\r\n\r\n".to_vec()));
        assert_eq!(message::read_body(&mut r, &h, 100, false).unwrap(), b"Wikipedia".to_vec());
        let mut r = BufReader::new(Cursor::new(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n".to_vec()));
        assert!(message::read_body(&mut r, &h, 8, false).is_err());
        let mut h = Headers::new();
        h.add("Content-Length", "3");
        let mut r = BufReader::new(Cursor::new(b"abcdef".to_vec()));
        assert_eq!(message::read_body(&mut r, &h, 100, false).unwrap(), b"abc".to_vec());
        h.0[0].1 = "-1".to_string();
        assert!(message::read_body(&mut r, &h, 100, false).is_err());
    }

    #[test]
    fn reads_headers() {
        let mut r = BufReader::new(Cursor::new(b"Content-Type: a/b\r\nConnection: keep-alive, Close\r\n\r\nrest".to_vec()));
        let mut room = 1000;
        let h = message::read_headers(&mut r, &mut room).unwrap();
        assert_eq!(h.get("content-type"), Some("a/b"));
        assert!(h.has_token("connection", "close"));
        let mut r = BufReader::new(Cursor::new(b"A: 1\r\nB: 2\r\n\r\n".to_vec()));
        let mut room = 8;
        assert!(message::read_headers(&mut r, &mut room).is_err());
        let mut r = BufReader::new(Cursor::new(b"Bad Name: 1\r\n\r\n".to_vec()));
        let mut room = 100;
        assert!(message::read_headers(&mut r, &mut room).is_err());
    }

    #[test]
    fn writes_messages() {
        let mut out = Vec::new();
        let mut h = Headers::new();
        h.add("Content-Length", "99");
        h.add("X", "y");
        message::write_message(&mut out, "HTTP/1.1 200 OK\r\n".to_string(), &h, b"hi").unwrap();
        assert_eq!(out, b"HTTP/1.1 200 OK\r\nX: y\r\nContent-Length: 2\r\n\r\nhi".to_vec());
        h.add("Evil", "a\r\nInjected: 1");
        assert!(message::write_message(&mut Vec::new(), String::new(), &h, b"").is_err());
    }
}

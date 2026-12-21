//! HTTP/1.1, as RFC 9112 has it, for a service that takes and sends request bodies: a threaded
//! server with keep-alive, and a client that reuses its connections. Plain HTTP only: TLS is
//! left to whatever stands in front.

mod client;
mod message;
mod server;

pub use client::{Client, Url};
pub use message::{Headers, Limits, Request, Response};
pub use server::serve;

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
        assert!(Url::parse("https://x").is_err());
        assert!(Url::parse("http://x:0").is_err());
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

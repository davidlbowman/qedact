mod client;
mod message;
mod query;
mod server;
mod stream;

pub use client::{BodyStream, Client, StreamedResponse, TlsSettings, Url, DEFAULT_CA_FILE};
pub use message::{Headers, Limits, Request, Response};
pub use query::query_string;
pub use server::{serve, serve_streaming, serve_with, Responder};
pub use tls::{CertifiedKey, ClientConfig, RootStore, ServerConfig};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn parses_urls() {
        let url = Url::parse("http://lgtm:4318/v1/logs").unwrap();
        assert_eq!((url.host.as_str(), url.port, url.path.as_str()), ("lgtm", 4318, "/v1/logs"));
        let url = Url::parse("http://loki").unwrap();
        assert_eq!((url.port, url.path.as_str()), (80, "/"));
        let url = Url::parse("http://[::1]:99/x").unwrap();
        assert_eq!((url.host.as_str(), url.port), ("::1", 99));
        assert!(!url.https);
        let url = Url::parse("https://x").unwrap();
        assert_eq!((url.host.as_str(), url.port, url.https), ("x", 443, true));
        assert_eq!(Url::parse("https://x:8443/a").unwrap().with_path("/b"), Url { host: "x".to_string(), port: 8443, path: "/b".to_string(), https: true });
        assert!(Url::parse("ftp://x").is_err());
        assert!(Url::parse("http://x:0").is_err());
    }

    fn client_for_test_pki(url: &Url, server_name: &str) -> Client {
        let mut roots = RootStore::new();
        roots.add_pem(include_str!("testdata/root.pem")).unwrap();
        Client::with_config(url, Duration::from_secs(10), Arc::new(ClientConfig::new(Arc::new(roots))), server_name)
    }

    #[test]
    fn serves_https_with_the_test_pki_and_checks_the_server_name() {
        let chain = tls::pem::certificates(include_str!("testdata/chain.pem")).unwrap();
        let key = tls::SigningKey::from_pem(include_str!("testdata/leaf.key.pem")).unwrap();
        let config = ServerConfig::new(CertifiedKey { chain, key });
        std::thread::spawn(move || {
            serve_with("127.0.0.1:19281", 2, Limits::default(), Duration::from_secs(10), Some(&config), |request| {
                Response::text(200, &format!("{} {} {}", request.method, request.target, request.body.len()))
            })
        });
        let url = Url::parse("https://127.0.0.1:19281/x").unwrap();
        let client = client_for_test_pki(&url, "localhost");
        let mut first = None;
        for _ in 0..50 {
            match client.send("POST", "/v1/traces", &Headers::new(), b"abc") {
                Ok(response) => {
                    first = Some(response);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let first = first.expect("no response from the TLS server");
        assert_eq!((first.status, first.body), (200, b"POST /v1/traces 3".to_vec()));
        let on_kept_connection = client.send("GET", "/again", &Headers::new(), b"").unwrap();
        assert_eq!(on_kept_connection.body, b"GET /again 0".to_vec());
        let expecting_another_name = client_for_test_pki(&url, "example.com");
        assert!(expecting_another_name.send("GET", "/", &Headers::new(), b"").is_err());
        let plain = Client::new(&Url::parse("http://127.0.0.1:19281").unwrap(), Duration::from_secs(5));
        assert!(plain.send("GET", "/", &Headers::new(), b"").is_err());
    }

    #[test]
    fn closes_the_connection_when_the_handler_says_so() {
        use std::io::{Read, Write};
        std::thread::spawn(|| {
            serve("127.0.0.1:19282", 1, Limits::default(), Duration::from_secs(10), |_| {
                let mut response = Response::text(503, "draining");
                response.headers.add("Connection", "close");
                response
            })
        });
        let mut connection = None;
        for _ in 0..50 {
            match std::net::TcpStream::connect("127.0.0.1:19282") {
                Ok(stream) => {
                    connection = Some(stream);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let mut connection = connection.expect("the server never listened");
        connection.write_all(b"GET /a HTTP/1.1\r\nHost: x\r\n\r\nGET /b HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut answered = String::new();
        connection.read_to_string(&mut answered).unwrap();
        assert_eq!(answered.matches("HTTP/1.1 503").count(), 1);
    }

    #[test]
    fn streams_a_response_in_chunks_and_keeps_the_connection() {
        std::thread::spawn(|| {
            serve_streaming("127.0.0.1:19283", 2, Limits::default(), Duration::from_secs(10), None, |request: &Request, responder: &mut Responder| {
                if request.path() != "/events" {
                    return Some(Response::text(200, "whole"));
                }
                let mut headers = Headers::new();
                headers.add("Content-Type", "text/event-stream");
                responder.start(200, &headers).ok()?;
                for event in ["data: one\n\n", "data: two\n\n", "data: [DONE]\n\n"] {
                    responder.send(event.as_bytes()).ok()?;
                    std::thread::sleep(Duration::from_millis(20));
                }
                None
            })
        });
        let client = Client::new(&Url::parse("http://127.0.0.1:19283").unwrap(), Duration::from_secs(5));
        let mut opened = None;
        for _ in 0..50 {
            match client.open("GET", "/events", &Headers::new(), b"") {
                Ok(response) => {
                    opened = Some(response);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let mut response = opened.expect("the server never listened");
        assert_eq!((response.status, response.headers.get("Transfer-Encoding")), (200, Some("chunked")));
        let mut pieces = Vec::new();
        while let Some(piece) = response.body.next_piece().unwrap() {
            pieces.push(String::from_utf8(piece).unwrap());
        }
        assert_eq!(pieces.concat(), "data: one\n\ndata: two\n\ndata: [DONE]\n\n");
        assert!(pieces.len() >= 3, "{pieces:?}");
        let whole = client.send("GET", "/events", &Headers::new(), b"").unwrap();
        assert_eq!(whole.body, b"data: one\n\ndata: two\n\ndata: [DONE]\n\n".to_vec());
        assert_eq!(client.send("GET", "/other", &Headers::new(), b"").unwrap().body, b"whole".to_vec());
    }

    #[test]
    fn reads_bodies_chunked_and_by_length_within_the_limit() {
        let mut chunked = Headers::new();
        chunked.add("transfer-encoding", "chunked");
        let mut input = BufReader::new(Cursor::new(b"4\r\nWiki\r\n5;x=1\r\npedia\r\n0\r\nT: 1\r\n\r\n".to_vec()));
        assert_eq!(message::read_body(&mut input, &chunked, 100, false).unwrap(), b"Wikipedia".to_vec());
        let mut input = BufReader::new(Cursor::new(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n".to_vec()));
        assert!(message::read_body(&mut input, &chunked, 8, false).is_err());
        let mut by_length = Headers::new();
        by_length.add("Content-Length", "3");
        let mut input = BufReader::new(Cursor::new(b"abcdef".to_vec()));
        assert_eq!(message::read_body(&mut input, &by_length, 100, false).unwrap(), b"abc".to_vec());
        by_length.0[0].1 = "-1".to_string();
        assert!(message::read_body(&mut input, &by_length, 100, false).is_err());
    }

    #[test]
    fn reads_headers_within_the_limit() {
        let mut input = BufReader::new(Cursor::new(b"Content-Type: a/b\r\nConnection: keep-alive, Close\r\n\r\nrest".to_vec()));
        let mut remaining_head = 1000;
        let headers = message::read_headers(&mut input, &mut remaining_head).unwrap();
        assert_eq!(headers.get("content-type"), Some("a/b"));
        assert!(headers.has_token("connection", "close"));
        let mut input = BufReader::new(Cursor::new(b"A: 1\r\nB: 2\r\n\r\n".to_vec()));
        let mut remaining_head = 8;
        assert!(message::read_headers(&mut input, &mut remaining_head).is_err());
        let mut input = BufReader::new(Cursor::new(b"Bad Name: 1\r\n\r\n".to_vec()));
        let mut remaining_head = 100;
        assert!(message::read_headers(&mut input, &mut remaining_head).is_err());
    }

    #[test]
    fn writes_its_own_content_length_and_refuses_header_injection() {
        let mut output = Vec::new();
        let mut headers = Headers::new();
        headers.add("Content-Length", "99");
        headers.add("X", "y");
        message::write_message(&mut output, "HTTP/1.1 200 OK\r\n".to_string(), &headers, b"hi").unwrap();
        assert_eq!(output, b"HTTP/1.1 200 OK\r\nX: y\r\nContent-Length: 2\r\n\r\nhi".to_vec());
        headers.add("Evil", "a\r\nInjected: 1");
        assert!(message::write_message(&mut Vec::new(), String::new(), &headers, b"").is_err());
    }
}

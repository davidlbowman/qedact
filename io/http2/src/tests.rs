//! HPACK against RFC 7541's examples, frames, and whole connections over loopback TCP.

use super::*;
use crate::frame::Head;
use crate::hpack::{huffman_decode, huffman_encode};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

// RFC 7541 Appendix C, extracted from the RFC's text: each sequence of header blocks, decoded by
// one decoder, with the header list and the dynamic table's size after each.
static C_3: [(&str, &[(&str, &str)], usize); 3] = [
    ("828684410f7777772e6578616d706c652e636f6d", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")], 57),
    ("828684be58086e6f2d6361636865", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com"), ("cache-control", "no-cache")], 110),
    ("828785bf400a637573746f6d2d6b65790c637573746f6d2d76616c7565", &[(":method", "GET"), (":scheme", "https"), (":path", "/index.html"), (":authority", "www.example.com"), ("custom-key", "custom-value")], 164),
];
static C_4: [(&str, &[(&str, &str)], usize); 3] = [
    ("828684418cf1e3c2e5f23a6ba0ab90f4ff", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")], 57),
    ("828684be5886a8eb10649cbf", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com"), ("cache-control", "no-cache")], 110),
    ("828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf", &[(":method", "GET"), (":scheme", "https"), (":path", "/index.html"), (":authority", "www.example.com"), ("custom-key", "custom-value")], 164),
];
static C_5: [(&str, &[(&str, &str)], usize); 3] = [
    ("4803333032580770726976617465611d4d6f6e2c203231204f637420323031332032303a31333a323120474d546e1768747470733a2f2f7777772e6578616d706c652e636f6d", &[(":status", "302"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("4803333037c1c0bf", &[(":status", "307"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("88c1611d4d6f6e2c203231204f637420323031332032303a31333a323220474d54c05a04677a69707738666f6f3d4153444a4b48514b425a584f5157454f50495541585157454f49553b206d61782d6167653d333630303b2076657273696f6e3d31", &[(":status", "200"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:22 GMT"), ("location", "https://www.example.com"), ("content-encoding", "gzip"), ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1")], 215),
];
static C_6: [(&str, &[(&str, &str)], usize); 3] = [
    ("488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3", &[(":status", "302"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("4883640effc1c0bf", &[(":status", "307"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("88c16196d07abe941054d444a8200595040b8166e084a62d1bffc05a839bd9ab77ad94e7821dd7f2e6c7b335dfdfcd5b3960d5af27087f3672c1ab270fb5291f9587316065c003ed4ee5b1063d5007", &[(":status", "200"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:22 GMT"), ("location", "https://www.example.com"), ("content-encoding", "gzip"), ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1")], 215),
];

fn unhex(s: &str) -> Vec<u8> {
    let digit = |c: u8| -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            _ => c - b'a' + 10,
        }
    };
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        out.push(digit(b[i]) * 16 + digit(b[i + 1]));
        i += 2;
    }
    out
}

fn owned(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

fn check_sequence(cases: &[(&str, &[(&str, &str)], usize)], table: usize) {
    let mut d = Decoder::new(table);
    for (hex, fields, size) in cases {
        let block = d.decode(&unhex(hex), 1 << 20).unwrap();
        assert_eq!(block.fields, owned(fields));
        assert!(!block.too_large);
        assert_eq!(d.table_size(), *size);
    }
}

#[test]
fn decodes_rfc7541_requests() {
    check_sequence(&C_3, 4096);
    check_sequence(&C_4, 4096);
}

#[test]
fn decodes_rfc7541_responses_with_eviction() {
    check_sequence(&C_5, 256);
    check_sequence(&C_6, 256);
}

#[test]
fn decodes_rfc7541_c2() {
    // C.2.1: a literal with indexing; C.2.2: without; C.2.3: never indexed; C.2.4: indexed.
    let mut d = Decoder::new(4096);
    let b = d.decode(&unhex("400a637573746f6d2d6b65790d637573746f6d2d686561646572"), 1000).unwrap();
    assert_eq!(b.fields, owned(&[("custom-key", "custom-header")]));
    assert_eq!(d.table_size(), 55);
    let b = d.decode(&unhex("040c2f73616d706c652f70617468"), 1000).unwrap();
    assert_eq!(b.fields, owned(&[(":path", "/sample/path")]));
    let b = d.decode(&unhex("100870617373776f726406736563726574"), 1000).unwrap();
    assert_eq!(b.fields, owned(&[("password", "secret")]));
    assert_eq!(d.table_size(), 55);
    let b = d.decode(&unhex("82"), 1000).unwrap();
    assert_eq!(b.fields, owned(&[(":method", "GET")]));
}

#[test]
fn huffman_round_trips() {
    // RFC 7541 C.4.1's value.
    let mut out = Vec::new();
    huffman_encode(b"www.example.com", &mut out);
    assert_eq!(out, unhex("f1e3c2e5f23a6ba0ab90f4ff"));
    let mut all = Vec::new();
    for b in 0..=255u8 {
        all.push(b);
    }
    let mut coded = Vec::new();
    huffman_encode(&all, &mut coded);
    let mut back = Vec::new();
    huffman_decode(&coded, &mut back).unwrap();
    assert_eq!(back, all);
    // Padding of 8 bits or more, padding that isn't all ones, and EOS are refused.
    let mut back = Vec::new();
    assert!(huffman_decode(&unhex("f1e3c2e5f23a6ba0ab90f4ffff"), &mut back).is_err());
    assert!(huffman_decode(&[0x00], &mut Vec::new()).is_err());
    assert!(huffman_decode(&[0xff, 0xff, 0xff, 0xff], &mut Vec::new()).is_err());
}

#[test]
fn refuses_bad_blocks() {
    let mut d = Decoder::new(4096);
    assert!(d.decode(&[0x80], 1000).is_err()); // index 0
    assert!(d.decode(&[0xbe], 1000).is_err()); // past the table
    assert!(d.decode(&[0x0f], 1000).is_err()); // truncated integer
    assert!(d.decode(&[0x0f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f], 1000).is_err()); // too large
    assert!(d.decode(&[0x00, 0x05, b'a'], 1000).is_err()); // truncated string
    assert!(d.decode(&[0x3f, 0xe2, 0x1f], 1000).is_err()); // size update over the limit
    assert!(Decoder::new(4096).decode(&[0x3f, 0xe1, 0x1f], 1000).is_ok()); // and at it
    assert!(d.decode(&[0x82, 0x20], 1000).is_err()); // size update after a field
    let b = d.decode(&[0x20, 0x82], 1000).unwrap(); // size update first, to 0
    assert_eq!(b.fields.len(), 1);
    // A list over the limit is read whole, but its fields past the limit aren't kept.
    let b = d.decode(&unhex("828684"), 70).unwrap();
    assert!(b.too_large);
    assert_eq!(b.fields.len(), 1);
}

#[test]
fn encodes_what_it_decodes() {
    let fields = owned(&[(":status", "200"), ("content-type", "application/grpc"), ("grpc-status", "0"), ("X-Upper", "v")]);
    let mut block = Vec::new();
    hpack::encode(&fields, &mut block);
    assert_eq!(block[0], 0x88);
    let b = Decoder::new(4096).decode(&block, 1000).unwrap();
    assert_eq!(b.fields, owned(&[(":status", "200"), ("content-type", "application/grpc"), ("grpc-status", "0"), ("x-upper", "v")]));
    let mut long = Vec::new();
    hpack::encode(&owned(&[("k", &"v".repeat(300))]), &mut long);
    assert_eq!(Decoder::new(4096).decode(&long, 1000).unwrap().fields[0].1.len(), 300);
}

#[test]
fn reads_and_writes_frames() {
    let mut out = Vec::new();
    frame::write(&mut out, frame::DATA, frame::END_STREAM, 0x8000_0003, b"hi");
    assert_eq!(out, vec![0, 0, 2, 0, 1, 0, 0, 0, 3, b'h', b'i']);
    let h = Head::parse(&[0x01, 0x00, 0x00, 1, 0x25, 0x80, 0, 0, 7]);
    assert_eq!(h, Head { len: 65536, kind: frame::HEADERS, flags: 0x25, stream: 7 });
    assert!(h.has(frame::END_STREAM) && h.has(frame::END_HEADERS) && h.has(frame::PRIORITY_FLAG));
    let padded = Head { len: 5, kind: frame::DATA, flags: frame::PADDED, stream: 1 };
    assert_eq!(frame::unpad(&padded, &[2, b'a', b'b', 0, 0]), Some((1, 3)));
    assert_eq!(frame::unpad(&padded, &[5, b'a', b'b', 0, 0]), None);
    // A header block split to the peer's frame size.
    let mut out = Vec::new();
    frame::headers(&mut out, 1, &[7u8; 20000], true, 16384);
    let first = Head::parse(&out);
    assert_eq!((first.len, first.kind, first.flags), (16384, frame::HEADERS, frame::END_STREAM));
    let second = Head::parse(&out[9 + 16384..]);
    assert_eq!((second.len, second.kind, second.flags), (20000 - 16384, frame::CONTINUATION, frame::END_HEADERS));
}

/// Echoes the body, upper-cased, with a trailer.
struct Upper;

impl Handler for Upper {
    fn handle(&self, request: Request) -> Response {
        let mut r = Response::new(200);
        r.headers.push(("x-path".to_string(), request.path.clone()));
        r.body = request.body.to_ascii_uppercase();
        r.trailers.push(("x-done".to_string(), "yes".to_string()));
        r
    }
}

/// A test client: frames out, frames in.
struct Client {
    s: TcpStream,
    buf: Vec<u8>,
    decoder: Decoder,
}

impl Client {
    fn send(&mut self, kind: u8, flags: u8, stream: u32, payload: &[u8]) {
        let mut out = Vec::new();
        frame::write(&mut out, kind, flags, stream, payload);
        self.s.write_all(&out).unwrap();
    }

    fn request(&mut self, stream: u32, path: &str, body: &[u8], extra: &[(&str, &str)]) {
        let mut fields = owned(&[(":method", "POST"), (":scheme", "http"), (":path", path), (":authority", "x")]);
        fields.extend(owned(extra));
        let mut block = Vec::new();
        hpack::encode(&fields, &mut block);
        self.send(frame::HEADERS, frame::END_HEADERS, stream, &block);
        self.send(frame::DATA, frame::END_STREAM, stream, body);
    }

    /// The next frame, or `None` once the server closes.
    fn next(&mut self) -> Option<(Head, Vec<u8>)> {
        loop {
            if self.buf.len() >= 9 {
                let h = Head::parse(&self.buf);
                if self.buf.len() >= 9 + h.len {
                    let payload = self.buf[9..9 + h.len].to_vec();
                    self.buf.drain(..9 + h.len);
                    return Some((h, payload));
                }
            }
            let mut b = [0u8; 4096];
            match self.s.read(&mut b) {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.buf.extend_from_slice(&b[..n]),
            }
        }
    }

    /// Frames until one of `kind` on `stream`.
    fn until(&mut self, kind: u8, stream: u32) -> (Head, Vec<u8>) {
        loop {
            let (h, p) = self.next().expect("the server closed");
            if h.kind == kind && h.stream == stream {
                return (h, p);
            }
        }
    }
}

/// Runs `client` against a server on loopback with `limits`.
fn with_server(limits: Limits, client: impl FnOnce(&mut Client) + Send) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nodelay(true).unwrap();
            serve_connection(stream, limits, Duration::from_secs(5), &Upper).unwrap();
        });
        let s = TcpStream::connect(address).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.set_nodelay(true).unwrap();
        let mut c = Client { s, buf: Vec::new(), decoder: Decoder::new(4096) };
        c.s.write_all(frame::PREFACE).unwrap();
        c.send(frame::SETTINGS, 0, 0, &[]);
        client(&mut c);
        c.s.shutdown(std::net::Shutdown::Both).unwrap();
    });
}

#[test]
fn answers_concurrent_streams() {
    with_server(Limits::new(1 << 20), |c| {
        let (h, _) = c.until(frame::SETTINGS, 0);
        assert!(!h.has(frame::ACK));
        c.request(1, "/a", b"one", &[]);
        c.request(3, "/b", b"two", &[]);
        let mut done = 0;
        let mut bodies = Vec::new();
        while done < 2 {
            let (h, p) = c.next().unwrap();
            match h.kind {
                frame::HEADERS => {
                    let fields = c.decoder.decode(&p, 10000).unwrap().fields;
                    if h.has(frame::END_STREAM) {
                        assert!(fields.contains(&("x-done".to_string(), "yes".to_string())));
                        done += 1;
                    } else {
                        assert_eq!(fields[0], (":status".to_string(), "200".to_string()));
                    }
                }
                frame::DATA => bodies.push((h.stream, p)),
                _ => {}
            }
        }
        bodies.sort();
        assert_eq!(bodies, vec![(1, b"ONE".to_vec()), (3, b"TWO".to_vec())]);
        // PING is answered.
        c.send(frame::PING, 0, 0, b"12345678");
        let (h, p) = c.until(frame::PING, 0);
        assert!(h.has(frame::ACK) && p == b"12345678");
    });
}

#[test]
fn respects_the_peers_flow_control() {
    with_server(Limits::new(1 << 20), |c| {
        // A window of 10 bytes for each stream.
        c.send(frame::SETTINGS, 0, 0, &[0, 4, 0, 0, 0, 10]);
        let body = vec![b'a'; 25];
        c.request(1, "/", &body, &[]);
        let (h, p) = c.until(frame::DATA, 1);
        assert_eq!((h.len, h.has(frame::END_STREAM)), (10, false));
        assert_eq!(p, vec![b'A'; 10]);
        c.send(frame::WINDOW_UPDATE, 0, 1, &20u32.to_be_bytes());
        let (h, _) = c.until(frame::DATA, 1);
        assert_eq!(h.len, 15);
        let (h, _) = c.until(frame::HEADERS, 1);
        assert!(h.has(frame::END_STREAM));
    });
}

#[test]
fn refuses_what_is_over_its_limits() {
    let mut limits = Limits::new(8);
    limits.max_streams = 1;
    limits.max_header_list = 300;
    with_server(limits, |c| {
        // A body over the limit gets the refusal, 413.
        c.request(1, "/", b"123456789", &[]);
        let (h, p) = c.until(frame::HEADERS, 1);
        assert!(h.has(frame::END_STREAM));
        assert_eq!(c.decoder.decode(&p, 10000).unwrap().fields[0].1, "413");
        // Headers over the limit get 431.
        let big = "v".repeat(400);
        c.request(3, "/", b"", &[("big", &big)]);
        let (_, p) = c.until(frame::HEADERS, 3);
        assert_eq!(c.decoder.decode(&p, 10000).unwrap().fields[0].1, "431");
        // A second stream while one is open is refused.
        let mut block = Vec::new();
        hpack::encode(&owned(&[(":method", "POST"), (":scheme", "http"), (":path", "/")]), &mut block);
        c.send(frame::HEADERS, frame::END_HEADERS, 5, &block);
        c.send(frame::HEADERS, frame::END_HEADERS, 7, &block);
        let (_, p) = c.until(frame::RST_STREAM, 7);
        assert_eq!(p, frame::REFUSED_STREAM.to_be_bytes().to_vec());
        // A malformed request is reset.
        c.send(frame::DATA, frame::END_STREAM, 5, b"x");
        let (h, _) = c.until(frame::HEADERS, 5);
        assert!(!h.has(frame::END_STREAM));
        c.until(frame::HEADERS, 5);
        let mut bad = Vec::new();
        hpack::encode(&owned(&[(":method", "POST"), (":path", "/")]), &mut bad);
        c.send(frame::HEADERS, frame::END_HEADERS | frame::END_STREAM, 9, &bad);
        let (_, p) = c.until(frame::RST_STREAM, 9);
        assert_eq!(p, frame::PROTOCOL_ERROR.to_be_bytes().to_vec());
        // A frame over the size limit is fatal.
        c.send(frame::DATA, 0, 11, &vec![0u8; 16385]);
        let (_, p) = c.until(frame::GOAWAY, 0);
        assert_eq!(&p[4..8], &frame::FRAME_SIZE_ERROR.to_be_bytes());
        assert!(c.next().is_none());
    });
}

#[test]
fn closes_on_protocol_errors() {
    with_server(Limits::new(100), |c| {
        c.until(frame::SETTINGS, 0);
        // A header block interrupted by another frame.
        c.send(frame::HEADERS, 0, 1, &[0x82]);
        c.send(frame::PING, 0, 0, b"12345678");
        let (_, p) = c.until(frame::GOAWAY, 0);
        assert_eq!(&p[4..8], &frame::PROTOCOL_ERROR.to_be_bytes());
    });
    with_server(Limits::new(100), |c| {
        // Bad HPACK is a compression error.
        c.send(frame::HEADERS, frame::END_HEADERS, 1, &[0x80]);
        let (_, p) = c.until(frame::GOAWAY, 0);
        assert_eq!(&p[4..8], &frame::COMPRESSION_ERROR.to_be_bytes());
    });
    with_server(Limits::new(100), |c| {
        // Data past the connection's window.
        c.send(frame::SETTINGS, 0, 0, &[0, 4, 0, 0, 0, 10]);
        c.request(1, "/", b"", &[]);
        c.send(frame::WINDOW_UPDATE, 0, 0, &0u32.to_be_bytes());
        let (_, p) = c.until(frame::GOAWAY, 0);
        assert_eq!(&p[4..8], &frame::PROTOCOL_ERROR.to_be_bytes());
    });
}

#[test]
fn refuses_a_bad_preface() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (stream, _) = listener.accept().unwrap();
            let _ = serve_connection(stream, Limits::new(100), Duration::from_secs(5), &Upper);
        });
        let mut s = TcpStream::connect(address).unwrap();
        s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut all = Vec::new();
        let _ = s.read_to_end(&mut all);
        // Our SETTINGS, then GOAWAY.
        let mut kinds = Vec::new();
        let mut at = 0;
        while at + 9 <= all.len() {
            let h = Head::parse(&all[at..]);
            kinds.push(h.kind);
            at += 9 + h.len;
        }
        assert_eq!(kinds.first(), Some(&frame::SETTINGS));
        assert_eq!(kinds.last(), Some(&frame::GOAWAY));
    });
}

#[test]
fn answers_calls_in_turn() {
    // Each call is answered as soon as its handler is done, with no wait for the next read.
    with_server(Limits::new(1 << 20), |c| {
        let start = std::time::Instant::now();
        for i in 0..200u32 {
            let id = 2 * i + 1;
            c.request(id, "/a", b"x", &[]);
            c.until(frame::HEADERS, id);
            c.until(frame::HEADERS, id);
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    });
}

/// Answers paths under `/early` from their headers.
struct Early;

impl Handler for Early {
    fn handle(&self, _: Request) -> Response {
        Response::new(200)
    }
    fn head(&self, request: &Request) -> Option<Response> {
        if request.path.starts_with("/early") {
            Some(Response::new(404))
        } else {
            None
        }
    }
}

#[test]
fn answers_from_headers_when_the_handler_says() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (stream, _) = listener.accept().unwrap();
            serve_connection(stream, Limits::new(100), Duration::from_secs(5), &Early).unwrap();
        });
        let s = TcpStream::connect(address).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut c = Client { s, buf: Vec::new(), decoder: Decoder::new(4096) };
        c.s.write_all(frame::PREFACE).unwrap();
        c.send(frame::SETTINGS, 0, 0, &[]);
        // A streaming call's headers, with no end in sight.
        let mut block = Vec::new();
        hpack::encode(&owned(&[(":method", "POST"), (":scheme", "http"), (":path", "/early/stream")]), &mut block);
        c.send(frame::HEADERS, frame::END_HEADERS, 1, &block);
        let (h, p) = c.until(frame::HEADERS, 1);
        assert!(h.has(frame::END_STREAM));
        assert_eq!(c.decoder.decode(&p, 10000).unwrap().fields[0].1, "404");
        let (_, p) = c.until(frame::RST_STREAM, 1);
        assert_eq!(p, frame::NO_ERROR.to_be_bytes().to_vec());
        // Data that was already on its way is dropped.
        c.send(frame::DATA, 0, 1, b"late");
        c.request(3, "/fine", b"", &[]);
        let (_, p) = c.until(frame::HEADERS, 3);
        assert_eq!(c.decoder.decode(&p, 10000).unwrap().fields[0].1, "200");
        c.s.shutdown(std::net::Shutdown::Both).unwrap();
    });
}

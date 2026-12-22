use super::*;
use crate::frame::FrameHeader;
use crate::hpack::{huffman_decode, huffman_encode, Decoder};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

static RFC7541_C3_REQUESTS_WITHOUT_HUFFMAN: [(&str, &[(&str, &str)], usize); 3] = [
    ("828684410f7777772e6578616d706c652e636f6d", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")], 57),
    ("828684be58086e6f2d6361636865", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com"), ("cache-control", "no-cache")], 110),
    ("828785bf400a637573746f6d2d6b65790c637573746f6d2d76616c7565", &[(":method", "GET"), (":scheme", "https"), (":path", "/index.html"), (":authority", "www.example.com"), ("custom-key", "custom-value")], 164),
];
static RFC7541_C4_REQUESTS_WITH_HUFFMAN: [(&str, &[(&str, &str)], usize); 3] = [
    ("828684418cf1e3c2e5f23a6ba0ab90f4ff", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")], 57),
    ("828684be5886a8eb10649cbf", &[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com"), ("cache-control", "no-cache")], 110),
    ("828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf", &[(":method", "GET"), (":scheme", "https"), (":path", "/index.html"), (":authority", "www.example.com"), ("custom-key", "custom-value")], 164),
];
static RFC7541_C5_RESPONSES_WITHOUT_HUFFMAN: [(&str, &[(&str, &str)], usize); 3] = [
    ("4803333032580770726976617465611d4d6f6e2c203231204f637420323031332032303a31333a323120474d546e1768747470733a2f2f7777772e6578616d706c652e636f6d", &[(":status", "302"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("4803333037c1c0bf", &[(":status", "307"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("88c1611d4d6f6e2c203231204f637420323031332032303a31333a323220474d54c05a04677a69707738666f6f3d4153444a4b48514b425a584f5157454f50495541585157454f49553b206d61782d6167653d333630303b2076657273696f6e3d31", &[(":status", "200"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:22 GMT"), ("location", "https://www.example.com"), ("content-encoding", "gzip"), ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1")], 215),
];
static RFC7541_C6_RESPONSES_WITH_HUFFMAN: [(&str, &[(&str, &str)], usize); 3] = [
    ("488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3", &[(":status", "302"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("4883640effc1c0bf", &[(":status", "307"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")], 222),
    ("88c16196d07abe941054d444a8200595040b8166e084a62d1bffc05a839bd9ab77ad94e7821dd7f2e6c7b335dfdfcd5b3960d5af27087f3672c1ab270fb5291f9587316065c003ed4ee5b1063d5007", &[(":status", "200"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:22 GMT"), ("location", "https://www.example.com"), ("content-encoding", "gzip"), ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1")], 215),
];

fn unhex(text: &str) -> Vec<u8> {
    hex::decode(text).unwrap()
}

fn owned(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    fields.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

fn check_sequence(cases: &[(&str, &[(&str, &str)], usize)], table_size_limit: usize) {
    let mut decoder = Decoder::new(table_size_limit);
    for (encoded, fields, table_size) in cases {
        let block = decoder.decode(&unhex(encoded), 1 << 20).unwrap();
        assert_eq!(block.fields, owned(fields));
        assert!(!block.over_list_limit);
        assert_eq!(decoder.table_size(), *table_size);
    }
}

#[test]
fn decodes_rfc7541_requests() {
    check_sequence(&RFC7541_C3_REQUESTS_WITHOUT_HUFFMAN, 4096);
    check_sequence(&RFC7541_C4_REQUESTS_WITH_HUFFMAN, 4096);
}

#[test]
fn decodes_rfc7541_responses_with_eviction() {
    check_sequence(&RFC7541_C5_RESPONSES_WITHOUT_HUFFMAN, 256);
    check_sequence(&RFC7541_C6_RESPONSES_WITH_HUFFMAN, 256);
}

#[test]
fn decodes_rfc7541_c2_literals_and_indexed_fields() {
    let mut decoder = Decoder::new(4096);
    let decoded = decoder.decode(&unhex("400a637573746f6d2d6b65790d637573746f6d2d686561646572"), 1000).unwrap();
    assert_eq!(decoded.fields, owned(&[("custom-key", "custom-header")]));
    assert_eq!(decoder.table_size(), 55);
    let decoded = decoder.decode(&unhex("040c2f73616d706c652f70617468"), 1000).unwrap();
    assert_eq!(decoded.fields, owned(&[(":path", "/sample/path")]));
    let decoded = decoder.decode(&unhex("100870617373776f726406736563726574"), 1000).unwrap();
    assert_eq!(decoded.fields, owned(&[("password", "secret")]));
    assert_eq!(decoder.table_size(), 55);
    let decoded = decoder.decode(&unhex("82"), 1000).unwrap();
    assert_eq!(decoded.fields, owned(&[(":method", "GET")]));
}

#[test]
fn huffman_round_trips_and_refuses_bad_padding_and_eos() {
    let mut output = Vec::new();
    huffman_encode(b"www.example.com", &mut output);
    assert_eq!(output, unhex("f1e3c2e5f23a6ba0ab90f4ff"));
    let mut all = Vec::new();
    for byte in 0..=255u8 {
        all.push(byte);
    }
    let mut coded = Vec::new();
    huffman_encode(&all, &mut coded);
    let mut back = Vec::new();
    huffman_decode(&coded, &mut back).unwrap();
    assert_eq!(back, all);
    let mut back = Vec::new();
    assert!(huffman_decode(&unhex("f1e3c2e5f23a6ba0ab90f4ffff"), &mut back).is_err());
    assert!(huffman_decode(&[0x00], &mut Vec::new()).is_err());
    assert!(huffman_decode(&[0xff, 0xff, 0xff, 0xff], &mut Vec::new()).is_err());
}

#[test]
fn refuses_bad_blocks_and_stops_keeping_fields_past_the_list_limit() {
    let mut decoder = Decoder::new(4096);
    assert!(decoder.decode(&[0x80], 1000).is_err());
    assert!(decoder.decode(&[0xbe], 1000).is_err());
    assert!(decoder.decode(&[0x0f], 1000).is_err());
    assert!(decoder.decode(&[0x0f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f], 1000).is_err());
    assert!(decoder.decode(&[0x00, 0x05, b'a'], 1000).is_err());
    assert!(decoder.decode(&[0x3f, 0xe2, 0x1f], 1000).is_err());
    assert!(Decoder::new(4096).decode(&[0x3f, 0xe1, 0x1f], 1000).is_ok());
    assert!(decoder.decode(&[0x82, 0x20], 1000).is_err());
    let decoded = decoder.decode(&[0x20, 0x82], 1000).unwrap();
    assert_eq!(decoded.fields.len(), 1);
    let decoded = decoder.decode(&unhex("828684"), 70).unwrap();
    assert!(decoded.over_list_limit);
    assert_eq!(decoded.fields.len(), 1);
}

#[test]
fn encodes_what_it_decodes() {
    let fields = owned(&[(":status", "200"), ("content-type", "application/grpc"), ("grpc-status", "0"), ("X-Upper", "v")]);
    let mut block = Vec::new();
    hpack::encode(&fields, &mut block);
    assert_eq!(block[0], 0x88);
    let decoded = Decoder::new(4096).decode(&block, 1000).unwrap();
    assert_eq!(decoded.fields, owned(&[(":status", "200"), ("content-type", "application/grpc"), ("grpc-status", "0"), ("x-upper", "v")]));
    let mut long = Vec::new();
    hpack::encode(&owned(&[("k", &"v".repeat(300))]), &mut long);
    assert_eq!(Decoder::new(4096).decode(&long, 1000).unwrap().fields[0].1.len(), 300);
}

#[test]
fn reads_and_writes_frames() {
    let mut output = Vec::new();
    frame::write(&mut output, frame::DATA, frame::END_STREAM, 0x8000_0003, b"hi");
    assert_eq!(output, vec![0, 0, 2, 0, 1, 0, 0, 0, 3, b'h', b'i']);
    let header = FrameHeader::parse(&[0x01, 0x00, 0x00, 1, 0x25, 0x80, 0, 0, 7]).unwrap();
    assert_eq!(header, FrameHeader { length: 65536, kind: frame::HEADERS, flags: 0x25, stream: 7 });
    assert!(header.has_flag(frame::END_STREAM) && header.has_flag(frame::END_HEADERS) && header.has_flag(frame::PRIORITY_FLAG));
    let padded = FrameHeader { length: 5, kind: frame::DATA, flags: frame::PADDED, stream: 1 };
    assert_eq!(frame::unpadded_range(&padded, &[2, b'a', b'b', 0, 0]), Some((1, 3)));
    assert_eq!(frame::unpadded_range(&padded, &[5, b'a', b'b', 0, 0]), None);
    let mut output = Vec::new();
    frame::write_header_block(&mut output, 1, &[7u8; 20000], true, 16384);
    let first = FrameHeader::parse(&output).unwrap();
    assert_eq!((first.length, first.kind, first.flags), (16384, frame::HEADERS, frame::END_STREAM));
    let second = FrameHeader::parse(&output[9 + 16384..]).unwrap();
    assert_eq!((second.length, second.kind, second.flags), (20000 - 16384, frame::CONTINUATION, frame::END_HEADERS));
}

struct UppercasingEcho;

impl Handler for UppercasingEcho {
    fn handle(&self, request: Request) -> Response {
        let mut response = Response::new(200);
        response.headers.push(("x-path".to_string(), request.path.clone()));
        response.body = request.body.to_ascii_uppercase();
        response.trailers.push(("x-done".to_string(), "yes".to_string()));
        response
    }
}

struct TestClient {
    tcp: TcpStream,
    received: Vec<u8>,
    decoder: Decoder,
}

impl TestClient {
    fn send(&mut self, kind: u8, flags: u8, stream: u32, payload: &[u8]) {
        let mut output = Vec::new();
        frame::write(&mut output, kind, flags, stream, payload);
        self.tcp.write_all(&output).unwrap();
    }

    fn request(&mut self, stream: u32, path: &str, body: &[u8], extra: &[(&str, &str)]) {
        let mut fields = owned(&[(":method", "POST"), (":scheme", "http"), (":path", path), (":authority", "x")]);
        fields.extend(owned(extra));
        let mut block = Vec::new();
        hpack::encode(&fields, &mut block);
        self.send(frame::HEADERS, frame::END_HEADERS, stream, &block);
        self.send(frame::DATA, frame::END_STREAM, stream, body);
    }

    fn next(&mut self) -> Option<(FrameHeader, Vec<u8>)> {
        loop {
            if self.received.len() >= frame::HEADER_LENGTH {
                let header = FrameHeader::parse(&self.received).unwrap();
                if self.received.len() >= frame::HEADER_LENGTH + header.length {
                    let payload = self.received[frame::HEADER_LENGTH..frame::HEADER_LENGTH + header.length].to_vec();
                    self.received.drain(..frame::HEADER_LENGTH + header.length);
                    return Some((header, payload));
                }
            }
            let mut buffer = [0u8; 4096];
            match self.tcp.read(&mut buffer) {
                Ok(0) | Err(_) => return None,
                Ok(read) => self.received.extend_from_slice(&buffer[..read]),
            }
        }
    }

    fn until(&mut self, kind: u8, stream: u32) -> (FrameHeader, Vec<u8>) {
        loop {
            let (header, payload) = self.next().expect("the server closed");
            if header.kind == kind && header.stream == stream {
                return (header, payload);
            }
        }
    }
}

fn with_server(limits: Limits, run_client: impl FnOnce(&mut TestClient) + Send) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nodelay(true).unwrap();
            serve_connection(stream, limits, Duration::from_secs(5), &UppercasingEcho).unwrap();
        });
        let tcp = TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        tcp.set_nodelay(true).unwrap();
        let mut client = TestClient { tcp, received: Vec::new(), decoder: Decoder::new(4096) };
        client.tcp.write_all(frame::CLIENT_PREFACE).unwrap();
        client.send(frame::SETTINGS, 0, 0, &[]);
        run_client(&mut client);
        client.tcp.shutdown(std::net::Shutdown::Both).unwrap();
    });
}

#[test]
fn answers_concurrent_streams() {
    with_server(Limits::new(1 << 20), |client| {
        let (header, _) = client.until(frame::SETTINGS, 0);
        assert!(!header.has_flag(frame::ACK));
        client.request(1, "/a", b"one", &[]);
        client.request(3, "/b", b"two", &[]);
        let mut done = 0;
        let mut bodies = Vec::new();
        while done < 2 {
            let (header, payload) = client.next().unwrap();
            match header.kind {
                frame::HEADERS => {
                    let fields = client.decoder.decode(&payload, 10000).unwrap().fields;
                    if header.has_flag(frame::END_STREAM) {
                        assert!(fields.contains(&("x-done".to_string(), "yes".to_string())));
                        done += 1;
                    } else {
                        assert_eq!(fields[0], (":status".to_string(), "200".to_string()));
                    }
                }
                frame::DATA => bodies.push((header.stream, payload)),
                _ => {}
            }
        }
        bodies.sort();
        assert_eq!(bodies, vec![(1, b"ONE".to_vec()), (3, b"TWO".to_vec())]);
        client.send(frame::PING, 0, 0, b"12345678");
        let (header, payload) = client.until(frame::PING, 0);
        assert!(header.has_flag(frame::ACK) && payload == b"12345678");
    });
}

#[test]
fn respects_the_peers_flow_control() {
    with_server(Limits::new(1 << 20), |client| {
        client.send(frame::SETTINGS, 0, 0, &[0, 4, 0, 0, 0, 10]);
        let body = vec![b'a'; 25];
        client.request(1, "/", &body, &[]);
        let (header, payload) = client.until(frame::DATA, 1);
        assert_eq!((header.length, header.has_flag(frame::END_STREAM)), (10, false));
        assert_eq!(payload, vec![b'A'; 10]);
        client.send(frame::WINDOW_UPDATE, 0, 1, &20u32.to_be_bytes());
        let (header, _) = client.until(frame::DATA, 1);
        assert_eq!(header.length, 15);
        let (header, _) = client.until(frame::HEADERS, 1);
        assert!(header.has_flag(frame::END_STREAM));
    });
}

#[test]
fn refuses_what_is_over_its_limits() {
    let mut limits = Limits::new(8);
    limits.max_streams = 1;
    limits.max_header_list = 300;
    with_server(limits, |client| {
        client.request(1, "/", b"123456789", &[]);
        let (header, payload) = client.until(frame::HEADERS, 1);
        assert!(header.has_flag(frame::END_STREAM));
        assert_eq!(client.decoder.decode(&payload, 10000).unwrap().fields[0].1, "413");
        let big = "v".repeat(400);
        client.request(3, "/", b"", &[("big", &big)]);
        let (_, payload) = client.until(frame::HEADERS, 3);
        assert_eq!(client.decoder.decode(&payload, 10000).unwrap().fields[0].1, "431");
        let mut block = Vec::new();
        hpack::encode(&owned(&[(":method", "POST"), (":scheme", "http"), (":path", "/")]), &mut block);
        client.send(frame::HEADERS, frame::END_HEADERS, 5, &block);
        client.send(frame::HEADERS, frame::END_HEADERS, 7, &block);
        let (_, payload) = client.until(frame::RST_STREAM, 7);
        assert_eq!(payload, frame::REFUSED_STREAM.to_be_bytes().to_vec());
        client.send(frame::DATA, frame::END_STREAM, 5, b"x");
        let (header, _) = client.until(frame::HEADERS, 5);
        assert!(!header.has_flag(frame::END_STREAM));
        client.until(frame::HEADERS, 5);
        let mut bad = Vec::new();
        hpack::encode(&owned(&[(":method", "POST"), (":path", "/")]), &mut bad);
        client.send(frame::HEADERS, frame::END_HEADERS | frame::END_STREAM, 9, &bad);
        let (_, payload) = client.until(frame::RST_STREAM, 9);
        assert_eq!(payload, frame::PROTOCOL_ERROR.to_be_bytes().to_vec());
        client.send(frame::DATA, 0, 11, &vec![0u8; 16385]);
        let (_, payload) = client.until(frame::GOAWAY, 0);
        assert_eq!(&payload[4..8], &frame::FRAME_SIZE_ERROR.to_be_bytes());
        assert!(client.next().is_none());
    });
}

#[test]
fn closes_on_protocol_errors() {
    with_server(Limits::new(100), |client| {
        client.until(frame::SETTINGS, 0);
        client.send(frame::HEADERS, 0, 1, &[0x82]);
        client.send(frame::PING, 0, 0, b"12345678");
        let (_, payload) = client.until(frame::GOAWAY, 0);
        assert_eq!(&payload[4..8], &frame::PROTOCOL_ERROR.to_be_bytes());
    });
    with_server(Limits::new(100), |client| {
        client.send(frame::HEADERS, frame::END_HEADERS, 1, &[0x80]);
        let (_, payload) = client.until(frame::GOAWAY, 0);
        assert_eq!(&payload[4..8], &frame::COMPRESSION_ERROR.to_be_bytes());
    });
    with_server(Limits::new(100), |client| {
        client.send(frame::SETTINGS, 0, 0, &[0, 4, 0, 0, 0, 10]);
        client.request(1, "/", b"", &[]);
        client.send(frame::WINDOW_UPDATE, 0, 0, &0u32.to_be_bytes());
        let (_, payload) = client.until(frame::GOAWAY, 0);
        assert_eq!(&payload[4..8], &frame::PROTOCOL_ERROR.to_be_bytes());
    });
}

#[test]
fn refuses_a_bad_preface() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (stream, _) = listener.accept().unwrap();
            let _ = serve_connection(stream, Limits::new(100), Duration::from_secs(5), &UppercasingEcho);
        });
        let mut tcp = TcpStream::connect(address).unwrap();
        tcp.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut all = Vec::new();
        let _ = tcp.read_to_end(&mut all);
        let mut kinds = Vec::new();
        let mut at = 0;
        while at + 9 <= all.len() {
            let header = FrameHeader::parse(&all[at..]).unwrap();
            kinds.push(header.kind);
            at += frame::HEADER_LENGTH + header.length;
        }
        assert_eq!(kinds.first(), Some(&frame::SETTINGS));
        assert_eq!(kinds.last(), Some(&frame::GOAWAY));
    });
}

#[test]
fn answers_each_call_without_waiting_for_the_next_read() {
    with_server(Limits::new(1 << 20), |client| {
        let start = std::time::Instant::now();
        for call_index in 0..200u32 {
            let id = 2 * call_index + 1;
            client.request(id, "/a", b"x", &[]);
            client.until(frame::HEADERS, id);
            client.until(frame::HEADERS, id);
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    });
}

struct AnswersEarlyPathsFromHeaders;

impl Handler for AnswersEarlyPathsFromHeaders {
    fn handle(&self, _: Request) -> Response {
        Response::new(200)
    }
    fn answer_from_headers(&self, request: &Request) -> Option<Response> {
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
            serve_connection(stream, Limits::new(100), Duration::from_secs(5), &AnswersEarlyPathsFromHeaders).unwrap();
        });
        let tcp = TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut client = TestClient { tcp, received: Vec::new(), decoder: Decoder::new(4096) };
        client.tcp.write_all(frame::CLIENT_PREFACE).unwrap();
        client.send(frame::SETTINGS, 0, 0, &[]);
        let mut block = Vec::new();
        hpack::encode(&owned(&[(":method", "POST"), (":scheme", "http"), (":path", "/early/stream")]), &mut block);
        client.send(frame::HEADERS, frame::END_HEADERS, 1, &block);
        let (header, payload) = client.until(frame::HEADERS, 1);
        assert!(header.has_flag(frame::END_STREAM));
        assert_eq!(client.decoder.decode(&payload, 10000).unwrap().fields[0].1, "404");
        let (_, payload) = client.until(frame::RST_STREAM, 1);
        assert_eq!(payload, frame::NO_ERROR.to_be_bytes().to_vec());
        client.send(frame::DATA, 0, 1, b"late");
        client.request(3, "/fine", b"", &[]);
        let (_, payload) = client.until(frame::HEADERS, 3);
        assert_eq!(client.decoder.decode(&payload, 10000).unwrap().fields[0].1, "200");
        client.tcp.shutdown(std::net::Shutdown::Both).unwrap();
    });
}

//! Framing, timeouts and the status a call ends with. The HTTP/2 underneath has its own tests,
//! and real clients are tried against `echo_otlp`.

use super::*;

fn echo(call: &Call) -> Result<Vec<u8>, Status> {
    match call.path.as_str() {
        "/x.Echo/Echo" => Ok(call.message.clone()),
        "/x.Echo/Fail" => Err(Status::new(code::UNAVAILABLE, "upstream down: 100%")),
        "/x.Echo/Slow" => {
            std::thread::sleep(Duration::from_millis(30));
            Ok(Vec::new())
        }
        _ => Err(Status::new(code::UNIMPLEMENTED, "")),
    }
}

fn request(path: &str, body: Vec<u8>, extra: &[(&str, &str)]) -> Request {
    let mut headers = vec![("content-type".to_string(), "application/grpc".to_string())];
    for (n, v) in extra {
        headers.push((n.to_string(), v.to_string()));
    }
    Request { method: "POST".to_string(), scheme: "http".to_string(), authority: "x".to_string(), path: path.to_string(), headers, body }
}

fn header<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

fn call(r: Request) -> Response {
    let service = Service { handler: &echo, max_message: 1000, methods: &[] };
    service.handle(r)
}

#[test]
fn answers_with_the_message_and_ok() {
    let r = call(request("/x.Echo/Echo", frame(b"hello"), &[]));
    assert_eq!(r.status, 200);
    assert_eq!(header(&r.headers, "content-type"), Some("application/grpc"));
    assert_eq!(r.body, frame(b"hello"));
    assert_eq!(header(&r.trailers, "grpc-status"), Some("0"));
}

#[test]
fn takes_gzip() {
    let mut body = vec![1];
    let z = gzip::compress(b"squeezed", 6);
    body.extend_from_slice(&(z.len() as u32).to_be_bytes());
    body.extend_from_slice(&z);
    let r = call(request("/x.Echo/Echo", body.clone(), &[("grpc-encoding", "gzip")]));
    assert_eq!(r.body, frame(b"squeezed"));
    // Compressed without saying how, or with an encoding we lack.
    let r = call(request("/x.Echo/Echo", body.clone(), &[]));
    assert_eq!(header(&r.headers, "grpc-status"), Some("13"));
    let r = call(request("/x.Echo/Echo", body, &[("grpc-encoding", "snappy")]));
    assert_eq!(header(&r.headers, "grpc-status"), Some("12"));
    // A gzip bomb is stopped at the limit.
    let big = gzip::compress(&vec![b'a'; 5000], 6);
    let mut body = vec![1];
    body.extend_from_slice(&(big.len() as u32).to_be_bytes());
    body.extend_from_slice(&big);
    let r = call(request("/x.Echo/Echo", body, &[("grpc-encoding", "gzip")]));
    assert_eq!(header(&r.headers, "grpc-status"), Some("8"));
}

#[test]
fn refuses_what_isnt_one_message() {
    let status = |body: Vec<u8>| {
        let r = call(request("/x.Echo/Echo", body, &[]));
        assert!(r.body.is_empty() && r.trailers.is_empty(), "trailers-only");
        header(&r.headers, "grpc-status").unwrap_or("").to_string()
    };
    assert_eq!(status(Vec::new()), "3");
    assert_eq!(status(vec![0, 0, 0, 0, 9, 1]), "3");
    let mut two = frame(b"a");
    two.extend(frame(b"b"));
    assert_eq!(status(two), "3");
    assert_eq!(status(vec![2, 0, 0, 0, 0]), "3");
    assert_eq!(status(vec![0, 0, 0, 0x10, 0]), "8");
}

#[test]
fn ends_with_the_handlers_status() {
    let r = call(request("/x.Echo/Fail", frame(b""), &[]));
    assert_eq!(header(&r.headers, "grpc-status"), Some("14"));
    assert_eq!(header(&r.headers, "grpc-message"), Some("upstream down: 100%25"));
    let r = call(request("/x.Echo/Slow", frame(b""), &[("grpc-timeout", "5m")]));
    assert_eq!(header(&r.headers, "grpc-status"), Some("4"));
    let r = call(request("/x.Echo/Slow", frame(b""), &[("grpc-timeout", "1S")]));
    assert_eq!(header(&r.trailers, "grpc-status"), Some("0"));
    // Not gRPC at all.
    let mut r = request("/x.Echo/Echo", frame(b""), &[]);
    r.headers[0].1 = "application/json".to_string();
    assert_eq!(call(r).status, 415);
    let mut r = request("/x.Echo/Echo", frame(b""), &[]);
    r.method = "GET".to_string();
    assert_eq!(call(r).status, 405);
    // Over a limit, before the body is whole.
    let service = Service { handler: &echo, max_message: 1000, methods: &[] };
    let r = service.refuse(&request("/x.Echo/Echo", Vec::new(), &[]), Refusal::BodyTooLarge);
    assert_eq!(header(&r.headers, "grpc-status"), Some("8"));
}

#[test]
fn parses_timeouts() {
    assert_eq!(parse_timeout("1H"), Some(Duration::from_secs(3600)));
    assert_eq!(parse_timeout("2M"), Some(Duration::from_secs(120)));
    assert_eq!(parse_timeout("30S"), Some(Duration::from_secs(30)));
    assert_eq!(parse_timeout("100m"), Some(Duration::from_millis(100)));
    assert_eq!(parse_timeout("99999999u"), Some(Duration::from_micros(99_999_999)));
    assert_eq!(parse_timeout("7n"), Some(Duration::from_nanos(7)));
    assert_eq!(parse_timeout("123456789S"), None);
    assert_eq!(parse_timeout("S"), None);
    assert_eq!(parse_timeout("-1S"), None);
    assert_eq!(parse_timeout("10s"), None);
}

#[test]
fn percent_encodes_messages() {
    assert_eq!(percent_encode("plain text"), "plain text");
    assert_eq!(percent_encode("50% é\n"), "50%25 %C3%A9%0A");
}

#[test]
fn answers_unserved_paths_from_their_headers() {
    let service = Service { handler: &echo, max_message: 1000, methods: &["/x.Echo/Echo"] };
    assert_eq!(service.head(&request("/x.Echo/Echo", Vec::new(), &[])), None);
    let r = service.head(&request("/grpc.reflection.v1.ServerReflection/ServerReflectionInfo", Vec::new(), &[])).unwrap();
    assert_eq!(header(&r.headers, "grpc-status"), Some("12"));
    let mut get = request("/x.Echo/Echo", Vec::new(), &[]);
    get.method = "GET".to_string();
    assert_eq!(service.head(&get).map(|r| r.status), Some(405));
}

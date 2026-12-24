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

fn request(path: &str, body: Vec<u8>, extra_headers: &[(&str, &str)]) -> Request {
    let mut headers = vec![("content-type".to_string(), "application/grpc".to_string())];
    for (name, value) in extra_headers {
        headers.push((name.to_string(), value.to_string()));
    }
    Request { method: "POST".to_string(), scheme: "http".to_string(), authority: "x".to_string(), path: path.to_string(), headers, body }
}

type UnaryHandler = fn(&Call) -> Result<Vec<u8>, Status>;

static ECHO: UnaryHandler = echo;

fn echo_service<'methods>(methods: &'methods [&'methods str]) -> Service<'methods, UnaryHandler> {
    Service { handler: &ECHO, max_message: 1000, methods }
}

fn call(request: Request) -> Response {
    echo_service(&[]).handle(request)
}

fn compressed_message(message: &[u8]) -> Vec<u8> {
    let compressed = gzip::compress(message, 6);
    let mut body = vec![COMPRESSED];
    body.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    body.extend_from_slice(&compressed);
    body
}

#[test]
fn answers_with_the_message_and_ok() {
    let response = call(request("/x.Echo/Echo", frame(b"hello"), &[]));
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/grpc"));
    assert_eq!(response.body, frame(b"hello"));
    assert_eq!(response.trailer("grpc-status"), Some("0"));
}

#[test]
fn takes_gzip_and_stops_a_gzip_bomb_at_the_limit() {
    let body = compressed_message(b"squeezed");
    let response = call(request("/x.Echo/Echo", body.clone(), &[("grpc-encoding", "gzip")]));
    assert_eq!(response.body, frame(b"squeezed"));
    let without_encoding = call(request("/x.Echo/Echo", body.clone(), &[]));
    assert_eq!(without_encoding.header("grpc-status"), Some("13"));
    let unknown_encoding = call(request("/x.Echo/Echo", body, &[("grpc-encoding", "snappy")]));
    assert_eq!(unknown_encoding.header("grpc-status"), Some("12"));
    let bomb = call(request("/x.Echo/Echo", compressed_message(&vec![b'a'; 5000]), &[("grpc-encoding", "gzip")]));
    assert_eq!(bomb.header("grpc-status"), Some("8"));
}

fn status_refusing(body: Vec<u8>) -> String {
    let response = call(request("/x.Echo/Echo", body, &[]));
    assert!(response.body.is_empty() && response.trailers.is_empty(), "trailers-only");
    response.header("grpc-status").unwrap_or("").to_string()
}

#[test]
fn refuses_what_isnt_one_message_with_trailers_only() {
    assert_eq!(status_refusing(Vec::new()), "3");
    assert_eq!(status_refusing(vec![0, 0, 0, 0, 9, 1]), "3");
    let mut two_messages = frame(b"a");
    two_messages.extend(frame(b"b"));
    assert_eq!(status_refusing(two_messages), "3");
    assert_eq!(status_refusing(vec![2, 0, 0, 0, 0]), "3");
    assert_eq!(status_refusing(vec![0, 0, 0, 0x10, 0]), "8");
}

#[test]
fn ends_with_the_handlers_status_or_the_deadline() {
    let failed = call(request("/x.Echo/Fail", frame(b""), &[]));
    assert_eq!(failed.header("grpc-status"), Some("14"));
    assert_eq!(failed.header("grpc-message"), Some("upstream down: 100%25"));
    let past_deadline = call(request("/x.Echo/Slow", frame(b""), &[("grpc-timeout", "5m")]));
    assert_eq!(past_deadline.header("grpc-status"), Some("4"));
    let within_deadline = call(request("/x.Echo/Slow", frame(b""), &[("grpc-timeout", "1S")]));
    assert_eq!(within_deadline.trailer("grpc-status"), Some("0"));
}

#[test]
fn refuses_requests_that_are_not_grpc_or_over_a_limit() {
    let mut json = request("/x.Echo/Echo", frame(b""), &[]);
    json.headers[0].1 = "application/json".to_string();
    assert_eq!(call(json).status, 415);
    let mut get = request("/x.Echo/Echo", frame(b""), &[]);
    get.method = "GET".to_string();
    assert_eq!(call(get).status, 405);
    let too_large = echo_service(&[]).refuse(&request("/x.Echo/Echo", Vec::new(), &[]), Refusal::BodyTooLarge);
    assert_eq!(too_large.header("grpc-status"), Some("8"));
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
fn survives_a_timeout_whose_unit_is_not_ascii() {
    assert_eq!(parse_timeout("5é"), None);
    let answered = call(request("/x.Echo/Echo", frame(b"abc"), &[("grpc-timeout", "5é")]));
    assert_eq!(answered.trailer("grpc-status"), Some("0"));
}

#[test]
fn percent_encodes_messages() {
    assert_eq!(percent_encode("plain text"), "plain text");
    assert_eq!(percent_encode("50% é\n"), "50%25 %C3%A9%0A");
}

#[test]
fn answers_unserved_paths_from_their_headers() {
    let service = echo_service(&["/x.Echo/Echo"]);
    assert_eq!(service.answer_from_headers(&request("/x.Echo/Echo", Vec::new(), &[])), None);
    let reflection = service.answer_from_headers(&request("/grpc.reflection.v1.ServerReflection/ServerReflectionInfo", Vec::new(), &[])).unwrap();
    assert_eq!(reflection.header("grpc-status"), Some("12"));
    let mut get = request("/x.Echo/Echo", Vec::new(), &[]);
    get.method = "GET".to_string();
    assert_eq!(service.answer_from_headers(&get).map(|response| response.status), Some(405));
}

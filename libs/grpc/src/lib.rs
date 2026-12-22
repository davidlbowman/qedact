use std::io;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use http2::{Handler, Refusal, Request, Response};
pub use http2::Transport;

pub mod code {
    pub const OK: u32 = 0;
    pub const CANCELLED: u32 = 1;
    pub const UNKNOWN: u32 = 2;
    pub const INVALID_ARGUMENT: u32 = 3;
    pub const DEADLINE_EXCEEDED: u32 = 4;
    pub const NOT_FOUND: u32 = 5;
    pub const PERMISSION_DENIED: u32 = 7;
    pub const RESOURCE_EXHAUSTED: u32 = 8;
    pub const FAILED_PRECONDITION: u32 = 9;
    pub const UNIMPLEMENTED: u32 = 12;
    pub const INTERNAL: u32 = 13;
    pub const UNAVAILABLE: u32 = 14;
    pub const UNAUTHENTICATED: u32 = 16;
}

pub const OTLP_TRACES: &str = "/opentelemetry.proto.collector.trace.v1.TraceService/Export";
pub const OTLP_METRICS: &str = "/opentelemetry.proto.collector.metrics.v1.MetricsService/Export";
pub const OTLP_LOGS: &str = "/opentelemetry.proto.collector.logs.v1.LogsService/Export";
pub const OTLP_METHODS: [&str; 3] = [OTLP_TRACES, OTLP_METRICS, OTLP_LOGS];

const MESSAGE_PREFIX_LENGTH: usize = 5;
const UNCOMPRESSED: u8 = 0;
const COMPRESSED: u8 = 1;
const MESSAGE_TOO_LARGE: &str = "message larger than the limit";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub code: u32,
    pub message: String,
}

impl Status {
    pub fn new(code: u32, message: &str) -> Status {
        Status { code, message: message.to_string() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub path: String,
    pub metadata: Vec<(String, String)>,
    pub message: Vec<u8>,
    pub deadline: Option<Instant>,
}

impl Call {
    pub fn metadata(&self, lowercase_name: &str) -> Option<&str> {
        self.metadata.iter().find(|(name, _)| name == lowercase_name).map(|(_, value)| value.as_str())
    }

    pub fn time_left(&self) -> Option<Duration> {
        self.deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_message: usize,
    pub http2: http2::Limits,
}

impl Limits {
    pub fn new(max_message: usize) -> Limits {
        Limits { max_message, http2: http2::Limits::new(max_message.saturating_add(MESSAGE_PREFIX_LENGTH)) }
    }
}

pub fn serve<H>(address: &str, connections: usize, limits: Limits, idle: Duration, methods: &[&str], handler: H) -> io::Result<()>
where
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    let listener = TcpListener::bind(address)?;
    serve_on(&listener, connections, limits, idle, &|tcp: TcpStream| Ok(tcp), methods, handler);
    Ok(())
}

pub fn serve_on<T, W, H>(listener: &TcpListener, connections: usize, limits: Limits, idle: Duration, wrap: &W, methods: &[&str], handler: H)
where
    T: Transport,
    W: Fn(TcpStream) -> io::Result<T> + Sync,
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    let service = Service { handler: &handler, max_message: limits.max_message, methods };
    http2::serve_on(listener, connections, limits.http2, idle, wrap, &service);
}

struct Service<'h, H> {
    handler: &'h H,
    max_message: usize,
    methods: &'h [&'h str],
}

impl<'h, H> Service<'h, H> {
    fn serves(&self, path: &str) -> bool {
        self.methods.is_empty() || self.methods.contains(&path)
    }
}

impl<'h, H> Handler for Service<'h, H>
where
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    fn handle(&self, request: Request) -> Response {
        if let Some(refusal) = http_refusal(&request) {
            return refusal;
        }
        let deadline = request.header("grpc-timeout").and_then(parse_timeout).map(|timeout| Instant::now() + timeout);
        let encoding = request.header("grpc-encoding").unwrap_or("identity").trim().to_string();
        let message = match unframe(&request.body, &encoding, self.max_message) {
            Ok(message) => message,
            Err(status) => return trailers_only(&status),
        };
        let Request { path, headers, .. } = request;
        let call = Call { path, metadata: headers, message, deadline };
        let result = (self.handler)(&call);
        if call.deadline.is_some_and(|deadline| Instant::now() > deadline) {
            return trailers_only(&Status::new(code::DEADLINE_EXCEEDED, "the deadline passed"));
        }
        match result {
            Ok(reply) => {
                let mut response = Response::new(200);
                response.headers = grpc_headers();
                response.body = frame(&reply);
                response.trailers.push(("grpc-status".to_string(), code::OK.to_string()));
                response
            }
            Err(status) => trailers_only(&status),
        }
    }

    fn answer_from_headers(&self, request: &Request) -> Option<Response> {
        if let Some(refusal) = http_refusal(request) {
            return Some(refusal);
        }
        if !self.serves(&request.path) {
            return Some(trailers_only(&Status::new(code::UNIMPLEMENTED, &format!("no method {}", request.path))));
        }
        None
    }

    fn refuse(&self, request: &Request, refusal: Refusal) -> Response {
        if !is_grpc(request) {
            return Response::new(refusal.status());
        }
        let message = match refusal {
            Refusal::BodyTooLarge => MESSAGE_TOO_LARGE,
            Refusal::HeadersTooLarge => "metadata larger than the limit",
        };
        trailers_only(&Status::new(code::RESOURCE_EXHAUSTED, message))
    }
}

fn http_refusal(request: &Request) -> Option<Response> {
    if request.method != "POST" {
        return Some(Response::new(405));
    }
    if !is_grpc(request) {
        return Some(Response::new(415));
    }
    None
}

fn is_grpc(request: &Request) -> bool {
    let content_type = request.header("content-type").unwrap_or("");
    content_type == "application/grpc" || content_type.starts_with("application/grpc+") || content_type.starts_with("application/grpc;")
}

fn grpc_headers() -> Vec<(String, String)> {
    vec![
        ("content-type".to_string(), "application/grpc".to_string()),
        ("grpc-accept-encoding".to_string(), "identity,gzip".to_string()),
    ]
}

fn trailers_only(status: &Status) -> Response {
    let mut response = Response::new(200);
    response.headers = grpc_headers();
    response.headers.push(("grpc-status".to_string(), status.code.to_string()));
    if !status.message.is_empty() {
        response.headers.push(("grpc-message".to_string(), percent_encode(&status.message)));
    }
    response
}

fn frame(message: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(message.len() + MESSAGE_PREFIX_LENGTH);
    framed.push(UNCOMPRESSED);
    framed.extend_from_slice(&(message.len() as u32).to_be_bytes());
    framed.extend_from_slice(message);
    framed
}

fn unframe(body: &[u8], encoding: &str, max_message: usize) -> Result<Vec<u8>, Status> {
    if body.len() < MESSAGE_PREFIX_LENGTH {
        return Err(Status::new(code::INVALID_ARGUMENT, "the request has no whole message"));
    }
    let compression = body[0];
    let length = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
    if length > max_message {
        return Err(Status::new(code::RESOURCE_EXHAUSTED, MESSAGE_TOO_LARGE));
    }
    let payload = &body[MESSAGE_PREFIX_LENGTH..];
    if payload.len() < length {
        return Err(Status::new(code::INVALID_ARGUMENT, "the message is cut short"));
    }
    if payload.len() > length {
        return Err(Status::new(code::INVALID_ARGUMENT, "a unary call takes one message"));
    }
    match (compression, encoding) {
        (UNCOMPRESSED, _) => Ok(payload.to_vec()),
        (COMPRESSED, "gzip") => gzip::decompress(payload, max_message).map_err(|error| match error {
            gzip::Error::TooLarge => Status::new(code::RESOURCE_EXHAUSTED, MESSAGE_TOO_LARGE),
            gzip::Error::Invalid => Status::new(code::INVALID_ARGUMENT, "bad gzip"),
        }),
        (COMPRESSED, "" | "identity") => Err(Status::new(code::INTERNAL, "a compressed message without grpc-encoding")),
        (COMPRESSED, _) => Err(Status::new(code::UNIMPLEMENTED, "grpc-encoding not supported; use gzip")),
        _ => Err(Status::new(code::INVALID_ARGUMENT, "bad message flag")),
    }
}

fn parse_timeout(text: &str) -> Option<Duration> {
    const MAX_DIGITS: usize = 8;
    let text = text.trim();
    if text.len() < 2 || text.len() > MAX_DIGITS + 1 {
        return None;
    }
    let (digits, unit) = text.split_at(text.len() - 1);
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let amount: u64 = digits.parse().ok()?;
    Some(match unit {
        "H" => Duration::from_secs(amount * 3600),
        "M" => Duration::from_secs(amount * 60),
        "S" => Duration::from_secs(amount),
        "m" => Duration::from_millis(amount),
        "u" => Duration::from_micros(amount),
        "n" => Duration::from_nanos(amount),
        _ => return None,
    })
}

fn percent_encode(text: &str) -> String {
    let mut encoded = String::new();
    for &byte in text.as_bytes() {
        if (0x20..0x7f).contains(&byte) && byte != b'%' {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&hex::encode(&[byte]).to_ascii_uppercase());
        }
    }
    encoded
}

#[cfg(test)]
mod tests;

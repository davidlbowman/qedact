//! gRPC's unary calls over HTTP/2, as gRPC's PROTOCOL-HTTP2 has them.
//!
//! A request is one length-prefixed message, compressed or not (`grpc-encoding: gzip`), with an
//! optional `grpc-timeout`. The handler gets the whole [`Call`] and gives the response message,
//! or a [`Status`] that is sent as trailers. Limits are refused with RESOURCE_EXHAUSTED, input
//! that isn't gRPC with INVALID_ARGUMENT, and a call past its deadline with DEADLINE_EXCEEDED.

use std::io;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use http2::{Handler, Refusal, Request, Response};
pub use http2::Transport;

/// gRPC's status codes.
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

/// The paths of OTLP's three export methods.
pub const OTLP_TRACES: &str = "/opentelemetry.proto.collector.trace.v1.TraceService/Export";
pub const OTLP_METRICS: &str = "/opentelemetry.proto.collector.metrics.v1.MetricsService/Export";
pub const OTLP_LOGS: &str = "/opentelemetry.proto.collector.logs.v1.LogsService/Export";
pub const OTLP_METHODS: [&str; 3] = [OTLP_TRACES, OTLP_METRICS, OTLP_LOGS];

/// A call's outcome when it isn't OK.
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

/// A unary call, read whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// `/package.Service/Method`.
    pub path: String,
    /// The request's header fields, lower-cased, pseudo-headers left out.
    pub metadata: Vec<(String, String)>,
    /// The request message, decompressed.
    pub message: Vec<u8>,
    /// When the client stops waiting, from `grpc-timeout`.
    pub deadline: Option<Instant>,
}

impl Call {
    /// The first metadata value named `name`, which must be lower-case.
    pub fn metadata(&self, name: &str) -> Option<&str> {
        for (n, v) in &self.metadata {
            if n == name {
                return Some(v.as_str());
            }
        }
        None
    }

    /// How long until the deadline, if there is one; zero once it has passed.
    pub fn time_left(&self) -> Option<Duration> {
        self.deadline.map(|d| d.saturating_duration_since(Instant::now()))
    }
}

/// What a connection may send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The largest request message, compressed on the wire or decompressed.
    pub max_message: usize,
    /// HTTP/2's own: header lists, frames, concurrent streams, windows.
    pub http2: http2::Limits,
}

impl Limits {
    pub fn new(max_message: usize) -> Limits {
        Limits { max_message, http2: http2::Limits::new(max_message.saturating_add(5)) }
    }
}

/// Serves gRPC on `address`, `connections` connections at a time, until the process ends. A
/// connection idle for `idle` is closed with GOAWAY; clients reconnect.
///
/// `methods` are the paths `handler` answers, such as [`OTLP_METHODS`]. A call to any other is
/// answered UNIMPLEMENTED from its headers, which also ends a streaming call that would
/// otherwise wait for a request that never ends.
pub fn serve<H>(address: &str, connections: usize, limits: Limits, idle: Duration, methods: &[&str], handler: H) -> io::Result<()>
where
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    let listener = TcpListener::bind(address)?;
    serve_on(&listener, connections, limits, idle, &|stream: TcpStream| Ok(stream), methods, handler);
    Ok(())
}

/// Like [`serve`], on a bound listener, with each connection passed through `wrap` first, such
/// as a TLS handshake that gives a [`Transport`].
pub fn serve_on<T, W, H>(listener: &TcpListener, connections: usize, limits: Limits, idle: Duration, wrap: &W, methods: &[&str], handler: H)
where
    T: Transport,
    W: Fn(TcpStream) -> io::Result<T> + Sync,
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    let service = Service { handler: &handler, max_message: limits.max_message, methods };
    http2::serve_on(listener, connections, limits.http2, idle, wrap, &service);
}

/// Serves one connection that is already accepted, until it closes.
pub fn serve_connection<T, H>(conn: T, limits: Limits, idle: Duration, methods: &[&str], handler: &H) -> io::Result<()>
where
    T: Transport,
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    let service = Service { handler, max_message: limits.max_message, methods };
    http2::serve_connection(conn, limits.http2, idle, &service)
}

struct Service<'h, H> {
    handler: &'h H,
    max_message: usize,
    /// The paths served; empty for all.
    methods: &'h [&'h str],
}

impl<'h, H> Handler for Service<'h, H>
where
    H: Fn(&Call) -> Result<Vec<u8>, Status> + Sync,
{
    fn handle(&self, request: Request) -> Response {
        if request.method != "POST" {
            return Response::new(405);
        }
        if !is_grpc(&request) {
            return Response::new(415);
        }
        let deadline = request.header("grpc-timeout").and_then(parse_timeout).map(|t| Instant::now() + t);
        let encoding = request.header("grpc-encoding").unwrap_or("identity").trim().to_string();
        let message = match unframe(&request.body, &encoding, self.max_message) {
            Ok(m) => m,
            Err(status) => return failed(&status),
        };
        let Request { path, headers, .. } = request;
        let call = Call { path, metadata: headers, message, deadline };
        let result = (self.handler)(&call);
        if call.deadline.is_some_and(|d| Instant::now() > d) {
            return failed(&Status::new(code::DEADLINE_EXCEEDED, "the deadline passed"));
        }
        match result {
            Ok(reply) => {
                let mut r = Response::new(200);
                r.headers = grpc_headers();
                r.body = frame(&reply);
                r.trailers.push(("grpc-status".to_string(), "0".to_string()));
                r
            }
            Err(status) => failed(&status),
        }
    }

    fn head(&self, request: &Request) -> Option<Response> {
        if request.method != "POST" {
            return Some(Response::new(405));
        }
        if !is_grpc(request) {
            return Some(Response::new(415));
        }
        if !self.methods.is_empty() && !self.methods.contains(&request.path.as_str()) {
            return Some(failed(&Status::new(code::UNIMPLEMENTED, &format!("no method {}", request.path))));
        }
        None
    }

    fn refuse(&self, request: &Request, why: Refusal) -> Response {
        if !is_grpc(request) {
            return Response::new(match why {
                Refusal::BodyTooLarge => 413,
                Refusal::HeadersTooLarge => 431,
            });
        }
        let message = match why {
            Refusal::BodyTooLarge => "message larger than the limit",
            Refusal::HeadersTooLarge => "metadata larger than the limit",
        };
        failed(&Status::new(code::RESOURCE_EXHAUSTED, message))
    }
}

fn is_grpc(request: &Request) -> bool {
    let t = request.header("content-type").unwrap_or("");
    t == "application/grpc" || t.starts_with("application/grpc+") || t.starts_with("application/grpc;")
}

fn grpc_headers() -> Vec<(String, String)> {
    vec![
        ("content-type".to_string(), "application/grpc".to_string()),
        ("grpc-accept-encoding".to_string(), "identity,gzip".to_string()),
    ]
}

/// A trailers-only response: the status in the one HEADERS frame.
fn failed(status: &Status) -> Response {
    let mut r = Response::new(200);
    r.headers = grpc_headers();
    r.headers.push(("grpc-status".to_string(), status.code.to_string()));
    if !status.message.is_empty() {
        r.headers.push(("grpc-message".to_string(), percent_encode(&status.message)));
    }
    r
}

/// A message with its 5-byte prefix, uncompressed.
pub fn frame(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len() + 5);
    out.push(0);
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// The one message of a unary request's body, decompressed.
pub fn unframe(body: &[u8], encoding: &str, max_message: usize) -> Result<Vec<u8>, Status> {
    if body.len() < 5 {
        return Err(Status::new(code::INVALID_ARGUMENT, "the request has no whole message"));
    }
    let flag = body[0];
    let len = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
    if len > max_message {
        return Err(Status::new(code::RESOURCE_EXHAUSTED, "message larger than the limit"));
    }
    if body.len() - 5 < len {
        return Err(Status::new(code::INVALID_ARGUMENT, "the message is cut short"));
    }
    if body.len() - 5 > len {
        return Err(Status::new(code::INVALID_ARGUMENT, "a unary call takes one message"));
    }
    let payload = &body[5..];
    match flag {
        0 => Ok(payload.to_vec()),
        1 => match encoding {
            "gzip" => match gzip::decompress(payload, max_message) {
                Ok(m) => Ok(m),
                Err(gzip::Error::TooLarge) => Err(Status::new(code::RESOURCE_EXHAUSTED, "message larger than the limit")),
                Err(gzip::Error::Invalid) => Err(Status::new(code::INVALID_ARGUMENT, "bad gzip")),
            },
            "" | "identity" => Err(Status::new(code::INTERNAL, "a compressed message without grpc-encoding")),
            _ => Err(Status::new(code::UNIMPLEMENTED, "grpc-encoding not supported; use gzip")),
        },
        _ => Err(Status::new(code::INVALID_ARGUMENT, "bad message flag")),
    }
}

/// `grpc-timeout`: up to 8 digits and a unit, H, M, S, m, u or n.
pub fn parse_timeout(text: &str) -> Option<Duration> {
    let text = text.trim();
    if text.len() < 2 || text.len() > 9 {
        return None;
    }
    let (digits, unit) = text.split_at(text.len() - 1);
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok()?;
    Some(match unit {
        "H" => Duration::from_secs(n * 3600),
        "M" => Duration::from_secs(n * 60),
        "S" => Duration::from_secs(n),
        "m" => Duration::from_millis(n),
        "u" => Duration::from_micros(n),
        "n" => Duration::from_nanos(n),
        _ => return None,
    })
}

/// `grpc-message`'s encoding: bytes outside printable ASCII, and `%`, as `%XX`.
pub fn percent_encode(text: &str) -> String {
    let digits = b"0123456789ABCDEF";
    let mut out = String::new();
    for &b in text.as_bytes() {
        if (0x20..0x7f).contains(&b) && b != b'%' {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(digits[(b >> 4) as usize] as char);
            out.push(digits[(b & 15) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests;

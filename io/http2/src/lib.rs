//! HTTP/2, as RFC 9113 has it, for a server whose clients know it speaks HTTP/2: cleartext with
//! prior knowledge ("h2c"), the way gRPC clients connect without TLS.
//!
//! Each connection has a thread that reads it and one that does the rest: frames, flow control
//! and writing. A request is read whole, then answered by the [`Handler`] on a thread of its own,
//! so a connection's streams are answered concurrently. The connection is anything that is a
//! [`Transport`], so a TLS stream can stand in for TCP.
//!
//! Limits are refused cleanly: a header list or body over its limit gets the handler's
//! [`Handler::refuse`] answer, a stream over the concurrency limit is refused with
//! REFUSED_STREAM, which clients retry, and a protocol error closes the connection with GOAWAY.

mod conn;
mod frame;
mod hpack;
mod tables;

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

pub use conn::serve_connection;
pub use hpack::{Decoder, Error as HpackError};

/// What a connection may ask of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longest header list, counted as RFC 9113 does (name, value and 32 for each field).
    pub max_header_list: usize,
    /// The largest frame payload this server takes (16 KiB to 16 MiB).
    pub max_frame: usize,
    /// How many streams a connection may have open, counting those whose handler still runs.
    pub max_streams: u32,
    /// The largest request body.
    pub max_body: usize,
    /// How much a stream may send before its window is replenished.
    pub stream_window: u32,
    /// How many body bytes a connection may hold across its streams, before the connection's
    /// window stops being replenished. At least twice `max_body`.
    pub connection_buffer: usize,
}

impl Limits {
    /// Limits for a body of at most `max_body`.
    pub fn new(max_body: usize) -> Limits {
        Limits {
            max_header_list: 64 * 1024,
            max_frame: 16384,
            max_streams: 100,
            max_body,
            stream_window: 1 << 20,
            connection_buffer: max_body.saturating_mul(2).max(1 << 20),
        }
    }
}

/// A request, read whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub method: String,
    pub scheme: String,
    pub authority: String,
    pub path: String,
    /// The fields that aren't pseudo-headers, lower-cased, in order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// The value of the first field named `name`, which must be lower-case.
    pub fn header(&self, name: &str) -> Option<&str> {
        for (n, v) in &self.headers {
            if n == name {
                return Some(v.as_str());
            }
        }
        None
    }
}

/// A response. With no body and no trailers, it is sent as one HEADERS frame that ends the stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub trailers: Vec<(String, String)>,
}

impl Response {
    pub fn new(status: u16) -> Response {
        Response { status, headers: Vec::new(), body: Vec::new(), trailers: Vec::new() }
    }
}

/// Why a request was refused before it was whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Its body would be longer than `max_body`.
    BodyTooLarge,
    /// Its header list is longer than `max_header_list`.
    HeadersTooLarge,
}

/// Answers requests. `handle` runs on a thread of its own for each request.
pub trait Handler: Sync {
    fn handle(&self, request: Request) -> Response;

    /// A chance to answer a request from its header fields alone, before its body is read, as
    /// for a path that isn't served. The answer ends the stream, and the body is dropped.
    fn head(&self, request: &Request) -> Option<Response> {
        let _ = request;
        None
    }

    /// The answer to a request refused before it was whole. `request` has what was read of it:
    /// for `HeadersTooLarge`, the fields that fit.
    fn refuse(&self, request: &Request, why: Refusal) -> Response {
        let _ = request;
        Response::new(match why {
            Refusal::BodyTooLarge => 413,
            Refusal::HeadersTooLarge => 431,
        })
    }
}

/// A connection's bytes, both ways: TCP, or TLS over it. It is split in two, since one thread
/// reads while another writes.
pub trait Transport: Send {
    type Reader: Read + Send;
    type Writer: Write + Send;

    fn split(self) -> io::Result<(Self::Reader, Self::Writer)>;

    /// Ends the connection both ways, so that a read in progress on the other half returns.
    fn close(writer: &mut Self::Writer);
}

impl Transport for TcpStream {
    type Reader = TcpStream;
    type Writer = TcpStream;

    fn split(self) -> io::Result<(TcpStream, TcpStream)> {
        let reader = self.try_clone()?;
        Ok((reader, self))
    }

    fn close(writer: &mut TcpStream) {
        let _ = writer.shutdown(std::net::Shutdown::Both);
    }
}

/// Serves HTTP/2 on `address` with `handler`, `connections` connections at a time, until the
/// process ends. A connection that sends nothing for `idle`, with no request in progress, is sent
/// GOAWAY and closed.
pub fn serve<H: Handler>(address: &str, connections: usize, limits: Limits, idle: Duration, handler: &H) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    serve_on(&listener, connections, limits, idle, &|stream: TcpStream| Ok(stream), handler);
    Ok(())
}

/// Like [`serve`], on a listener that is already bound, and with each accepted connection
/// passed through `wrap` first: a TLS handshake, say. A connection `wrap` fails is dropped. The
/// socket's reads and writes time out after `idle`, which bounds the handshake and a peer that
/// stops reading; read timeouts after it are waited out.
pub fn serve_on<T, W, H>(listener: &TcpListener, connections: usize, limits: Limits, idle: Duration, wrap: &W, handler: &H)
where
    T: Transport,
    W: Fn(TcpStream) -> io::Result<T> + Sync,
    H: Handler,
{
    std::thread::scope(|scope| {
        for _ in 0..connections.max(1) {
            scope.spawn(move || loop {
                if let Ok((stream, _)) = listener.accept() {
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_read_timeout(Some(idle));
                    let _ = stream.set_write_timeout(Some(idle));
                    if let Ok(conn) = wrap(stream) {
                        let _ = serve_connection(conn, limits, idle, handler);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests;

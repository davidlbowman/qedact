mod connection;
mod frame;
mod hpack;
mod tables;

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

pub use connection::serve_connection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_header_list: usize,
    pub max_frame: usize,
    pub max_streams: u32,
    pub max_body: usize,
    pub stream_window: u32,
    pub connection_buffer: usize,
}

impl Limits {
    pub fn new(max_body: usize) -> Limits {
        const ONE_MIB: usize = 1 << 20;
        Limits {
            max_header_list: 64 * 1024,
            max_frame: frame::DEFAULT_MAX_FRAME_SIZE,
            max_streams: 100,
            max_body,
            stream_window: ONE_MIB as u32,
            connection_buffer: max_body.saturating_mul(2).max(ONE_MIB),
        }
    }
}

fn first_field_value<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields.iter().find(|(field, _)| field == name).map(|(_, value)| value.as_str())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub method: String,
    pub scheme: String,
    pub authority: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, lowercase_name: &str) -> Option<&str> {
        first_field_value(&self.headers, lowercase_name)
    }
}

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

    pub fn header(&self, lowercase_name: &str) -> Option<&str> {
        first_field_value(&self.headers, lowercase_name)
    }

    pub fn trailer(&self, lowercase_name: &str) -> Option<&str> {
        first_field_value(&self.trailers, lowercase_name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BodyTooLarge,
    HeadersTooLarge,
}

impl Refusal {
    pub fn status(self) -> u16 {
        match self {
            Refusal::BodyTooLarge => 413,
            Refusal::HeadersTooLarge => 431,
        }
    }
}

pub trait Handler: Sync {
    fn handle(&self, request: Request) -> Response;

    fn answer_from_headers(&self, request: &Request) -> Option<Response> {
        let _ = request;
        None
    }

    fn refuse(&self, request: &Request, refusal: Refusal) -> Response {
        let _ = request;
        Response::new(refusal.status())
    }
}

pub trait Transport: Send {
    type Reader: Read + Send;
    type Writer: Write + Send;

    fn split(self) -> io::Result<(Self::Reader, Self::Writer)>;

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

pub fn serve<H: Handler>(address: &str, connections: usize, limits: Limits, idle: Duration, handler: &H) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    serve_on(&listener, connections, limits, idle, &|tcp: TcpStream| Ok(tcp), handler);
    Ok(())
}

pub fn serve_on<T, W, H>(listener: &TcpListener, connections: usize, limits: Limits, idle: Duration, wrap: &W, handler: &H)
where
    T: Transport,
    W: Fn(TcpStream) -> io::Result<T> + Sync,
    H: Handler,
{
    std::thread::scope(|scope| {
        for _ in 0..connections.max(1) {
            scope.spawn(move || loop {
                if let Ok((tcp, _)) = listener.accept() {
                    let _ = tcp.set_nodelay(true);
                    let _ = tcp.set_read_timeout(Some(idle));
                    let _ = tcp.set_write_timeout(Some(idle));
                    if let Ok(transport) = wrap(tcp) {
                        let _ = serve_connection(transport, limits, idle, handler);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests;

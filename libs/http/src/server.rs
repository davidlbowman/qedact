use std::io::{self, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use crate::message::{
    invalid, read_body, read_headers, read_line, reason_phrase, write_chunk, write_chunked_head, write_last_chunk, write_message, Headers, Limits, Request, Response,
};
use crate::stream::Stream;
use tls::{ServerConfig, TlsStream};

pub fn serve<H>(address: &str, threads: usize, limits: Limits, idle: Duration, handler: H) -> io::Result<()>
where
    H: Fn(&Request) -> Response + Sync,
{
    serve_with(address, threads, limits, idle, None, handler)
}

pub fn serve_with<H>(address: &str, threads: usize, limits: Limits, idle: Duration, tls: Option<&ServerConfig>, handler: H) -> io::Result<()>
where
    H: Fn(&Request) -> Response + Sync,
{
    serve_streaming(address, threads, limits, idle, tls, |request: &Request, _: &mut Responder| Some(handler(request)))
}

pub struct Responder<'a> {
    stream: &'a mut Stream,
    started: bool,
}

impl<'a> Responder<'a> {
    pub fn start(&mut self, status: u16, headers: &Headers) -> io::Result<()> {
        if self.started {
            return Err(invalid("the response has already started"));
        }
        self.started = true;
        write_chunked_head(self.stream, format!("HTTP/1.1 {status} {}\r\n", reason_phrase(status)), headers)
    }

    pub fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.started {
            return Err(invalid("start the response before sending its body"));
        }
        write_chunk(self.stream, bytes)
    }
}

pub fn serve_streaming<H>(address: &str, threads: usize, limits: Limits, idle: Duration, tls: Option<&ServerConfig>, handler: H) -> io::Result<()>
where
    H: Fn(&Request, &mut Responder) -> Option<Response> + Sync,
{
    let listener = TcpListener::bind(address)?;
    let listener = &listener;
    let handler = &handler;
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(move || loop {
                if let Ok((stream, _)) = listener.accept() {
                    let _ = serve_connection(stream, tls, limits, idle, handler);
                }
            });
        }
    });
    Ok(())
}

fn serve_connection<H>(tcp: TcpStream, tls: Option<&ServerConfig>, limits: Limits, idle: Duration, handler: &H) -> io::Result<()>
where
    H: Fn(&Request, &mut Responder) -> Option<Response>,
{
    tcp.set_read_timeout(Some(idle))?;
    tcp.set_write_timeout(Some(idle))?;
    tcp.set_nodelay(true)?;
    let stream = match tls {
        None => Stream::Plain(tcp),
        Some(config) => Stream::Tls(Box::new(TlsStream::accept(tcp, config).map_err(io::Error::from)?)),
    };
    let mut reader = BufReader::new(stream);
    let result = answer_requests(&mut reader, limits, handler);
    reader.get_mut().close();
    result
}

fn error_status(error: &io::Error, remaining_head: usize) -> Option<u16> {
    match error.kind() {
        io::ErrorKind::OutOfMemory => Some(413),
        io::ErrorKind::InvalidData if remaining_head == 0 => Some(431),
        io::ErrorKind::InvalidData => Some(400),
        _ => None,
    }
}

fn answer_requests<H>(reader: &mut BufReader<Stream>, limits: Limits, handler: &H) -> io::Result<()>
where
    H: Fn(&Request, &mut Responder) -> Option<Response>,
{
    loop {
        let mut remaining_head = limits.max_head;
        let request = match read_request(reader, &mut remaining_head, limits.max_body) {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(()),
            Err(error) => {
                let Some(status) = error_status(&error, remaining_head) else {
                    return Err(error);
                };
                let mut response = Response::text(status, reason_phrase(status));
                response.headers.add("Connection", "close");
                return send(reader.get_mut(), &response);
            }
        };
        let client_closes = request.headers.has_token("Connection", "close");
        let mut responder = Responder { stream: reader.get_mut(), started: false };
        let answer = handler(&request, &mut responder);
        if responder.started {
            write_last_chunk(reader.get_mut())?;
            if client_closes {
                return Ok(());
            }
            continue;
        }
        let mut response = answer.unwrap_or_else(|| Response::text(500, "the handler answered nothing"));
        let handler_closes = response.headers.has_token("Connection", "close");
        if client_closes && !handler_closes {
            response.headers.add("Connection", "close");
        }
        send(reader.get_mut(), &response)?;
        if client_closes || handler_closes {
            return Ok(());
        }
    }
}

fn read_request_line(reader: &mut BufReader<Stream>, remaining_head: &mut usize) -> io::Result<Option<String>> {
    loop {
        match read_line(reader, remaining_head)? {
            None => return Ok(None),
            Some(line) if line.is_empty() => continue,
            Some(line) => return Ok(Some(line)),
        }
    }
}

fn read_request(reader: &mut BufReader<Stream>, remaining_head: &mut usize, max_body: usize) -> io::Result<Option<Request>> {
    let Some(line) = read_request_line(reader, remaining_head)? else {
        return Ok(None);
    };
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(invalid("bad request line"));
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(invalid("unsupported HTTP version"));
    }
    let mut headers = read_headers(reader, remaining_head)?;
    if version == "HTTP/1.0" && !headers.has_token("Connection", "keep-alive") {
        headers.add("Connection", "close");
    }
    if headers.has_token("Expect", "100-continue") {
        let stream = reader.get_mut();
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        stream.flush()?;
    }
    let body = read_body(reader, &headers, max_body, false)?;
    Ok(Some(Request { method: method.to_string(), target: target.to_string(), headers, body }))
}

fn send(stream: &mut Stream, response: &Response) -> io::Result<()> {
    let status_line = format!("HTTP/1.1 {} {}\r\n", response.status, reason_phrase(response.status));
    write_message(stream, status_line, &response.headers, &response.body)
}

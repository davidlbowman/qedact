//! A server whose threads each take a connection and answer its requests in turn.

use std::io::{self, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use crate::message::{invalid, read_body, read_headers, read_line, reason, write_message, Limits, Request, Response};

/// Answers requests on `address` with `handler`, on `threads` threads, until the process ends.
/// A connection that sends nothing for `idle` is closed.
pub fn serve<H>(address: &str, threads: usize, limits: Limits, idle: Duration, handler: H) -> io::Result<()>
where
    H: Fn(&Request) -> Response + Sync,
{
    let listener = TcpListener::bind(address)?;
    let listener = &listener;
    let handler = &handler;
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(move || loop {
                if let Ok((stream, _)) = listener.accept() {
                    let _ = connection(stream, limits, idle, handler);
                }
            });
        }
    });
    Ok(())
}

fn connection<H>(stream: TcpStream, limits: Limits, idle: Duration, handler: &H) -> io::Result<()>
where
    H: Fn(&Request) -> Response,
{
    stream.set_read_timeout(Some(idle))?;
    stream.set_nodelay(true)?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut room = limits.head;
        let request = match read_request(&mut reader, &mut writer, &mut room, limits.body) {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(()),
            Err(e) => {
                let status = match e.kind() {
                    io::ErrorKind::OutOfMemory => 413,
                    io::ErrorKind::InvalidData if room == 0 => 431,
                    io::ErrorKind::InvalidData => 400,
                    _ => return Err(e),
                };
                let mut response = Response::text(status, reason(status));
                response.headers.add("Connection", "close");
                return send(&mut writer, &response);
            }
        };
        let close = request.headers.has_token("Connection", "close");
        let mut response = handler(&request);
        if close {
            response.headers.add("Connection", "close");
        }
        send(&mut writer, &response)?;
        if close {
            return Ok(());
        }
    }
}

fn read_request(
    reader: &mut BufReader<TcpStream>,
    writer: &mut TcpStream,
    room: &mut usize,
    body_limit: usize,
) -> io::Result<Option<Request>> {
    // RFC 9112 asks a server to ignore empty lines before a request.
    let line = loop {
        match read_line(reader, room)? {
            None => return Ok(None),
            Some(line) if line.is_empty() => continue,
            Some(line) => break line,
        }
    };
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(invalid("bad request line"));
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(invalid("unsupported HTTP version"));
    }
    let mut headers = read_headers(reader, room)?;
    if version == "HTTP/1.0" && !headers.has_token("Connection", "keep-alive") {
        headers.add("Connection", "close");
    }
    if headers.has_token("Expect", "100-continue") {
        writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let body = read_body(reader, &headers, body_limit, false)?;
    Ok(Some(Request { method: method.to_string(), target: target.to_string(), headers, body }))
}

fn send(out: &mut TcpStream, response: &Response) -> io::Result<()> {
    let head = format!("HTTP/1.1 {} {}\r\n", response.status, reason(response.status));
    write_message(out, head, &response.headers, &response.body)
}

//! Reading and writing messages: start lines, header fields, and bodies by length or in chunks.

use std::io::{self, BufRead, Read, Write};

/// Header fields, in the order they came. Names compare without case.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Headers(pub Vec<(String, String)>);

impl Headers {
    pub fn new() -> Headers {
        Headers(Vec::new())
    }

    /// The first value of the field `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        for (k, v) in &self.0 {
            if k.eq_ignore_ascii_case(name) {
                return Some(v.as_str());
            }
        }
        None
    }

    pub fn add(&mut self, name: &str, value: &str) {
        self.0.push((name.to_string(), value.to_string()));
    }

    /// Whether the field `name` lists `token`, as `Connection: close` does.
    pub fn has_token(&self, name: &str, token: &str) -> bool {
        for (k, v) in &self.0 {
            if k.eq_ignore_ascii_case(name) {
                for part in v.split(',') {
                    if part.trim().eq_ignore_ascii_case(token) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub method: String,
    /// The request target, as `/v1/traces?x=1`.
    pub target: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Request {
    /// The target without its query.
    pub fn path(&self) -> &str {
        match self.target.find('?') {
            Some(i) => &self.target[..i],
            None => &self.target,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, content_type: &str, body: Vec<u8>) -> Response {
        let mut headers = Headers::new();
        if !body.is_empty() || !content_type.is_empty() {
            headers.add("Content-Type", content_type);
        }
        Response { status, headers, body }
    }

    pub fn text(status: u16, text: &str) -> Response {
        Response::new(status, "text/plain; charset=utf-8", text.as_bytes().to_vec())
    }
}

/// How much a peer may send.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The start line and header fields together.
    pub head: usize,
    pub body: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { head: 64 * 1024, body: 64 * 1024 * 1024 }
    }
}

pub(crate) fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_string())
}

/// One line, without its CRLF or LF. `None` at the end of the stream before any byte.
pub(crate) fn read_line<R: BufRead>(input: &mut R, room: &mut usize) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    loop {
        let (done, used) = {
            let available = input.fill_buf()?;
            if available.is_empty() {
                if line.is_empty() {
                    return Ok(None);
                }
                return Err(invalid("stream ended inside a line"));
            }
            match available.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    line.extend_from_slice(&available[..i]);
                    (true, i + 1)
                }
                None => {
                    line.extend_from_slice(available);
                    (false, available.len())
                }
            }
        };
        input.consume(used);
        if used > *room {
            return Err(invalid("header section too large"));
        }
        *room -= used;
        if done {
            break;
        }
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    String::from_utf8(line).map(Some).map_err(|_| invalid("header is not text"))
}

/// The header fields up to the empty line.
pub(crate) fn read_headers<R: BufRead>(input: &mut R, room: &mut usize) -> io::Result<Headers> {
    let mut headers = Headers::new();
    loop {
        let Some(line) = read_line(input, room)? else {
            return Err(invalid("stream ended inside the header"));
        };
        if line.is_empty() {
            return Ok(headers);
        }
        let Some(colon) = line.find(':') else {
            return Err(invalid("header field without a colon"));
        };
        let name = &line[..colon];
        if name.is_empty() || name.bytes().any(|b| b <= b' ' || b >= 127) {
            return Err(invalid("bad header name"));
        }
        headers.add(name, line[colon + 1..].trim());
    }
}

/// The body that `headers` announce: by `Transfer-Encoding: chunked`, by `Content-Length`, or
/// none. A response with neither may run to the end of the stream (`to_end`).
pub(crate) fn read_body<R: BufRead>(input: &mut R, headers: &Headers, limit: usize, to_end: bool) -> io::Result<Vec<u8>> {
    if let Some(coding) = headers.get("Transfer-Encoding") {
        if !coding.trim().eq_ignore_ascii_case("chunked") {
            return Err(invalid("unsupported transfer coding"));
        }
        return read_chunked(input, limit);
    }
    if let Some(length) = headers.get("Content-Length") {
        let Some(n) = parse_decimal(length.trim()) else {
            return Err(invalid("bad Content-Length"));
        };
        if n > limit {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "body too large".to_string()));
        }
        let mut body = vec![0u8; n];
        input.read_exact(&mut body)?;
        return Ok(body);
    }
    if !to_end {
        return Ok(Vec::new());
    }
    let mut body = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(body);
        }
        if body.len() + n > limit {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "body too large".to_string()));
        }
        body.extend_from_slice(&buf[..n]);
    }
}

fn read_chunked<R: BufRead>(input: &mut R, limit: usize) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut room = 4096;
        let Some(line) = read_line(input, &mut room)? else {
            return Err(invalid("stream ended inside a chunked body"));
        };
        let size_text = match line.find(';') {
            Some(i) => &line[..i],
            None => line.as_str(),
        };
        let Some(size) = parse_hex(size_text.trim()) else {
            return Err(invalid("bad chunk size"));
        };
        if size == 0 {
            // The trailer fields, which nothing here needs.
            let mut room = 64 * 1024;
            read_headers(input, &mut room)?;
            return Ok(body);
        }
        if size > limit - body.len() {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "body too large".to_string()));
        }
        let start = body.len();
        body.resize(start + size, 0);
        input.read_exact(&mut body[start..])?;
        let mut crlf = [0u8; 2];
        input.read_exact(&mut crlf)?;
        if &crlf != b"\r\n" {
            return Err(invalid("chunk without CRLF"));
        }
    }
}

pub(crate) fn parse_decimal(text: &str) -> Option<usize> {
    if text.is_empty() || text.len() > 18 {
        return None;
    }
    let mut n: usize = 0;
    for b in text.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n * 10 + (b - b'0') as usize;
    }
    Some(n)
}

fn parse_hex(text: &str) -> Option<usize> {
    if text.is_empty() || text.len() > 15 {
        return None;
    }
    let mut n: usize = 0;
    for b in text.bytes() {
        let d = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return None,
        };
        n = n * 16 + d as usize;
    }
    Some(n)
}

/// Writes the header fields and the body, with a `Content-Length` in place of any the caller
/// gave, after a start line that the caller has written into `head`.
pub(crate) fn write_message<W: Write>(out: &mut W, mut head: String, headers: &Headers, body: &[u8]) -> io::Result<()> {
    for (k, v) in &headers.0 {
        if k.eq_ignore_ascii_case("Content-Length") || k.eq_ignore_ascii_case("Transfer-Encoding") {
            continue;
        }
        if k.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
            return Err(invalid("header field with a line break"));
        }
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("Content-Length: ");
    head.push_str(&body.len().to_string());
    head.push_str("\r\n\r\n");
    let mut all = head.into_bytes();
    all.extend_from_slice(body);
    out.write_all(&all)?;
    out.flush()
}

pub(crate) fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Status",
    }
}

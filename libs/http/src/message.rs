use std::io::{self, BufRead, Read, Write};

pub(crate) const DEFAULT_MAX_HEAD: usize = 64 * 1024;
pub(crate) const DEFAULT_MAX_BODY: usize = 64 * 1024 * 1024;
const MAX_CHUNK_SIZE_LINE: usize = 4096;
const READ_TO_END_BUFFER: usize = 8192;
const MAX_DECIMAL_DIGITS: usize = 18;
const MAX_HEX_DIGITS: usize = 15;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Headers(pub Vec<(String, String)>);

impl Headers {
    pub fn new() -> Headers {
        Headers(Vec::new())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(field, _)| field.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    pub fn add(&mut self, name: &str, value: &str) {
        self.0.push((name.to_string(), value.to_string()));
    }

    pub fn has_token(&self, name: &str, token: &str) -> bool {
        self.0.iter().filter(|(field, _)| field.eq_ignore_ascii_case(name)).any(|(_, value)| value.split(',').any(|part| part.trim().eq_ignore_ascii_case(token)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub target: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Request {
    pub fn path(&self) -> &str {
        match self.target.find('?') {
            Some(query_start) => &self.target[..query_start],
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

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_head: usize,
    pub max_body: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { max_head: DEFAULT_MAX_HEAD, max_body: DEFAULT_MAX_BODY }
    }
}

pub(crate) fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_string())
}

pub(crate) fn body_too_large() -> io::Error {
    io::Error::new(io::ErrorKind::OutOfMemory, "body too large".to_string())
}

pub(crate) fn read_line<R: BufRead>(input: &mut R, remaining_head: &mut usize) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    loop {
        let (found_end, consumed) = {
            let available = input.fill_buf()?;
            if available.is_empty() {
                if line.is_empty() {
                    return Ok(None);
                }
                return Err(invalid("stream ended inside a line"));
            }
            match available.iter().position(|&byte| byte == b'\n') {
                Some(newline) => {
                    line.extend_from_slice(&available[..newline]);
                    (true, newline + 1)
                }
                None => {
                    line.extend_from_slice(available);
                    (false, available.len())
                }
            }
        };
        input.consume(consumed);
        if consumed > *remaining_head {
            return Err(invalid("header section too large"));
        }
        *remaining_head -= consumed;
        if found_end {
            break;
        }
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    String::from_utf8(line).map(Some).map_err(|_| invalid("header is not text"))
}

pub(crate) fn read_headers<R: BufRead>(input: &mut R, remaining_head: &mut usize) -> io::Result<Headers> {
    let mut headers = Headers::new();
    loop {
        let Some(line) = read_line(input, remaining_head)? else {
            return Err(invalid("stream ended inside the header"));
        };
        if line.is_empty() {
            return Ok(headers);
        }
        let Some(colon) = line.find(':') else {
            return Err(invalid("header field without a colon"));
        };
        let name = &line[..colon];
        if name.is_empty() || name.bytes().any(|byte| byte <= b' ' || byte >= 127) {
            return Err(invalid("bad header name"));
        }
        headers.add(name, line[colon + 1..].trim());
    }
}

pub(crate) fn read_body<R: BufRead>(input: &mut R, headers: &Headers, max_body: usize, unframed_runs_to_end: bool) -> io::Result<Vec<u8>> {
    if let Some(coding) = headers.get("Transfer-Encoding") {
        if !coding.trim().eq_ignore_ascii_case("chunked") {
            return Err(invalid("unsupported transfer coding"));
        }
        return read_chunked(input, max_body);
    }
    if let Some(length) = headers.get("Content-Length") {
        let Some(length) = parse_decimal(length.trim()) else {
            return Err(invalid("bad Content-Length"));
        };
        if length > max_body {
            return Err(body_too_large());
        }
        let mut body = vec![0u8; length];
        input.read_exact(&mut body)?;
        return Ok(body);
    }
    if !unframed_runs_to_end {
        return Ok(Vec::new());
    }
    let mut body = Vec::new();
    let mut buffer = [0u8; READ_TO_END_BUFFER];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            return Ok(body);
        }
        if body.len() + read > max_body {
            return Err(body_too_large());
        }
        body.extend_from_slice(&buffer[..read]);
    }
}

fn read_chunked<R: BufRead>(input: &mut R, max_body: usize) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut remaining_line = MAX_CHUNK_SIZE_LINE;
        let Some(line) = read_line(input, &mut remaining_line)? else {
            return Err(invalid("stream ended inside a chunked body"));
        };
        let size_without_extensions = line.split(';').next().unwrap_or("");
        let Some(size) = parse_hex(size_without_extensions.trim()) else {
            return Err(invalid("bad chunk size"));
        };
        if size == 0 {
            let mut remaining_trailer = DEFAULT_MAX_HEAD;
            read_headers(input, &mut remaining_trailer)?;
            return Ok(body);
        }
        if size > max_body - body.len() {
            return Err(body_too_large());
        }
        let start = body.len();
        body.resize(start + size, 0);
        input.read_exact(&mut body[start..])?;
        let mut line_end = [0u8; 2];
        input.read_exact(&mut line_end)?;
        if &line_end != b"\r\n" {
            return Err(invalid("chunk without CRLF"));
        }
    }
}

fn parse_digits(text: &str, radix: u32, max_digits: usize) -> Option<usize> {
    if text.is_empty() || text.len() > max_digits {
        return None;
    }
    let mut number: usize = 0;
    for character in text.chars() {
        number = number * radix as usize + character.to_digit(radix)? as usize;
    }
    Some(number)
}

pub(crate) fn parse_decimal(text: &str) -> Option<usize> {
    parse_digits(text, 10, MAX_DECIMAL_DIGITS)
}

fn parse_hex(text: &str) -> Option<usize> {
    parse_digits(text, 16, MAX_HEX_DIGITS)
}

fn push_header_fields(head: &mut String, headers: &Headers) -> io::Result<()> {
    for (name, value) in &headers.0 {
        if name.eq_ignore_ascii_case("Content-Length") || name.eq_ignore_ascii_case("Transfer-Encoding") {
            continue;
        }
        if name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
            return Err(invalid("header field with a line break"));
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    Ok(())
}

pub(crate) fn write_message<W: Write>(output: &mut W, mut head: String, headers: &Headers, body: &[u8]) -> io::Result<()> {
    push_header_fields(&mut head, headers)?;
    head.push_str("Content-Length: ");
    head.push_str(&body.len().to_string());
    head.push_str("\r\n\r\n");
    let mut message = head.into_bytes();
    message.extend_from_slice(body);
    output.write_all(&message)?;
    output.flush()
}

pub(crate) fn write_chunked_head<W: Write>(output: &mut W, mut head: String, headers: &Headers) -> io::Result<()> {
    push_header_fields(&mut head, headers)?;
    head.push_str("Transfer-Encoding: chunked\r\n\r\n");
    output.write_all(head.as_bytes())?;
    output.flush()
}

pub(crate) fn write_chunk<W: Write>(output: &mut W, bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    let mut chunk = format!("{:x}\r\n", bytes.len()).into_bytes();
    chunk.extend_from_slice(bytes);
    chunk.extend_from_slice(b"\r\n");
    output.write_all(&chunk)?;
    output.flush()
}

pub(crate) fn write_last_chunk<W: Write>(output: &mut W) -> io::Result<()> {
    output.write_all(b"0\r\n\r\n")?;
    output.flush()
}

pub(crate) enum BodyFraming {
    Length(usize),
    Chunked { left_in_chunk: usize },
    ToEnd,
    Finished,
}

pub(crate) fn body_framing(headers: &Headers, has_no_body: bool) -> io::Result<BodyFraming> {
    if has_no_body {
        return Ok(BodyFraming::Finished);
    }
    if let Some(coding) = headers.get("Transfer-Encoding") {
        if !coding.trim().eq_ignore_ascii_case("chunked") {
            return Err(invalid("unsupported transfer coding"));
        }
        return Ok(BodyFraming::Chunked { left_in_chunk: 0 });
    }
    match headers.get("Content-Length") {
        Some(length) => parse_decimal(length.trim()).map(BodyFraming::Length).ok_or_else(|| invalid("bad Content-Length")),
        None => Ok(BodyFraming::ToEnd),
    }
}

pub(crate) fn read_piece<R: BufRead>(input: &mut R, framing: &mut BodyFraming) -> io::Result<Option<Vec<u8>>> {
    let mut buffer = [0u8; READ_TO_END_BUFFER];
    loop {
        match framing {
            BodyFraming::Finished => return Ok(None),
            BodyFraming::Length(0) => {
                *framing = BodyFraming::Finished;
                return Ok(None);
            }
            BodyFraming::Length(left) => {
                let wanted = (*left).min(buffer.len());
                let read = input.read(&mut buffer[..wanted])?;
                if read == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "body ended early".to_string()));
                }
                *left -= read;
                return Ok(Some(buffer[..read].to_vec()));
            }
            BodyFraming::ToEnd => {
                let read = input.read(&mut buffer)?;
                if read == 0 {
                    *framing = BodyFraming::Finished;
                    return Ok(None);
                }
                return Ok(Some(buffer[..read].to_vec()));
            }
            BodyFraming::Chunked { left_in_chunk: 0 } => {
                let mut remaining_line = MAX_CHUNK_SIZE_LINE;
                let Some(line) = read_line(input, &mut remaining_line)? else {
                    return Err(invalid("stream ended inside a chunked body"));
                };
                let size_without_extensions = line.split(';').next().unwrap_or("");
                let Some(size) = parse_hex(size_without_extensions.trim()) else {
                    return Err(invalid("bad chunk size"));
                };
                if size == 0 {
                    let mut remaining_trailer = DEFAULT_MAX_HEAD;
                    read_headers(input, &mut remaining_trailer)?;
                    *framing = BodyFraming::Finished;
                    return Ok(None);
                }
                *framing = BodyFraming::Chunked { left_in_chunk: size };
            }
            BodyFraming::Chunked { left_in_chunk } => {
                let wanted = (*left_in_chunk).min(buffer.len());
                let read = input.read(&mut buffer[..wanted])?;
                if read == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "chunk ended early".to_string()));
                }
                *left_in_chunk -= read;
                if *left_in_chunk == 0 {
                    let mut line_end = [0u8; 2];
                    input.read_exact(&mut line_end)?;
                    if &line_end != b"\r\n" {
                        return Err(invalid("chunk without CRLF"));
                    }
                }
                return Ok(Some(buffer[..read].to_vec()));
            }
        }
    }
}

pub(crate) fn reason_phrase(status: u16) -> &'static str {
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

//! JSON values, parsed from text and printed back, as in RFC 8259.
//!
//! A number keeps its text, so what is parsed prints back with the same digits. Objects keep their
//! keys in order, and duplicates too. Nesting deeper than [`MAX_DEPTH`] is refused, so hostile
//! input can't exhaust the stack.

/// How deeply arrays and objects may nest.
pub const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// A number, as it was written.
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The value under `key`, if this is an object that has it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => {
                for (k, v) in members {
                    if k == key {
                        return Some(v);
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// A number that is a whole number from 0 to 2^64 - 1.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(n) => parse_u64(n),
            _ => None,
        }
    }

    /// A number, as a float.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => parse_f64(n),
            _ => None,
        }
    }
}

/// Why text isn't JSON, and the byte where that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub at: usize,
    pub reason: &'static str,
}

/// Parses `text`, which must hold one value and nothing else but whitespace.
pub fn parse(text: &str) -> Result<Value, Error> {
    parse_with(text, false)
}

/// Like [`parse`], but a `#` outside a string starts a comment to the end of its line. For
/// configuration files.
pub fn parse_commented(text: &str) -> Result<Value, Error> {
    parse_with(text, true)
}

/// Like [`parse`], with another limit on nesting, for trusted input that nests deeply. The parser
/// recurses, so the caller's stack has to have room for it.
pub fn parse_nested(text: &str, max_depth: usize) -> Result<Value, Error> {
    let mut p = Parser { bytes: text.as_bytes(), at: 0, comments: false, max_depth };
    let value = p.value(0)?;
    p.space();
    if p.at != p.bytes.len() {
        return Err(p.error("text after the value"));
    }
    Ok(value)
}

fn parse_with(text: &str, comments: bool) -> Result<Value, Error> {
    let mut p = Parser { bytes: text.as_bytes(), at: 0, comments, max_depth: MAX_DEPTH };
    let value = p.value(0)?;
    p.space();
    if p.at != p.bytes.len() {
        return Err(p.error("text after the value"));
    }
    Ok(value)
}

/// Parses the longest JSON value at the start of `text`, after any whitespace, and gives it with
/// the number of bytes that it took.
pub fn parse_prefix(text: &str) -> Result<(Value, usize), Error> {
    let mut p = Parser { bytes: text.as_bytes(), at: 0, comments: false, max_depth: MAX_DEPTH };
    let value = p.value(0)?;
    Ok((value, p.at))
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    comments: bool,
    max_depth: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, reason: &'static str) -> Error {
        Error { at: self.at, reason }
    }

    fn peek(&self) -> Option<u8> {
        if self.at < self.bytes.len() { Some(self.bytes[self.at]) } else { None }
    }

    fn space(&mut self) {
        while let Some(b) = self.peek() {
            if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                self.at += 1;
            } else if b == b'#' && self.comments {
                while let Some(c) = self.peek() {
                    if c == b'\n' {
                        break;
                    }
                    self.at += 1;
                }
            } else {
                break;
            }
        }
    }

    fn expect(&mut self, word: &[u8], reason: &'static str) -> Result<(), Error> {
        if self.bytes.len() - self.at >= word.len() && &self.bytes[self.at..self.at + word.len()] == word {
            self.at += word.len();
            Ok(())
        } else {
            Err(self.error(reason))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        self.space();
        match self.peek() {
            None => Err(self.error("no value")),
            Some(b'n') => self.expect(b"null", "not a value").map(|_| Value::Null),
            Some(b't') => self.expect(b"true", "not a value").map(|_| Value::Bool(true)),
            Some(b'f') => self.expect(b"false", "not a value").map(|_| Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => {
                if depth >= self.max_depth {
                    return Err(self.error("nested too deeply"));
                }
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Value::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Value::Array(items));
                        }
                        _ => return Err(self.error("expected , or ]")),
                    }
                }
            }
            Some(b'{') => {
                if depth >= self.max_depth {
                    return Err(self.error("nested too deeply"));
                }
                self.at += 1;
                let mut members = Vec::new();
                self.space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Value::Object(members));
                }
                loop {
                    self.space();
                    if self.peek() != Some(b'"') {
                        return Err(self.error("expected a key"));
                    }
                    let key = self.string()?;
                    self.space();
                    self.expect(b":", "expected :")?;
                    let value = self.value(depth + 1)?;
                    members.push((key, value));
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Value::Object(members));
                        }
                        _ => return Err(self.error("expected , or }")),
                    }
                }
            }
            Some(b) if b == b'-' || (b'0'..=b'9').contains(&b) => self.number(),
            Some(_) => Err(self.error("not a value")),
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while let Some(b) = self.peek() {
            if !(b'0'..=b'9').contains(&b) {
                break;
            }
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        if self.peek() == Some(b'0') {
            self.at += 1;
        } else if self.digits() == 0 {
            return Err(self.error("bad number"));
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return Err(self.error("bad number"));
            }
        }
        if self.peek() == Some(b'e') || self.peek() == Some(b'E') {
            self.at += 1;
            if self.peek() == Some(b'+') || self.peek() == Some(b'-') {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(self.error("bad number"));
            }
        }
        let text = core::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| self.error("bad number"))?;
        Ok(Value::Number(text.to_string()))
    }

    fn hex4(&mut self) -> Result<u32, Error> {
        if self.bytes.len() - self.at < 4 {
            return Err(self.error("short \\u escape"));
        }
        let mut v: u32 = 0;
        for _ in 0..4 {
            let b = self.bytes[self.at];
            let d = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return Err(self.error("bad \\u escape")),
            };
            v = v * 16 + d as u32;
            self.at += 1;
        }
        Ok(v)
    }

    fn string(&mut self) -> Result<String, Error> {
        self.at += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            self.at += 1;
            match b {
                b'"' => break,
                b'\\' => {
                    let Some(e) = self.peek() else {
                        return Err(self.error("unterminated string"));
                    };
                    self.at += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut c = self.hex4()?;
                            if (0xD800..0xDC00).contains(&c) {
                                if self.expect(b"\\u", "lone surrogate").is_ok() {
                                    let low = self.hex4()?;
                                    if !(0xDC00..0xE000).contains(&low) {
                                        return Err(self.error("lone surrogate"));
                                    }
                                    c = 0x10000 + ((c - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    return Err(self.error("lone surrogate"));
                                }
                            } else if (0xDC00..0xE000).contains(&c) {
                                return Err(self.error("lone surrogate"));
                            }
                            let Some(ch) = char::from_u32(c) else {
                                return Err(self.error("bad \\u escape"));
                            };
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(self.error("bad escape")),
                    }
                }
                0..=0x1f => return Err(self.error("control character in string")),
                _ => out.push(b),
            }
        }
        // The input was text, and escapes add whole characters, so this holds.
        String::from_utf8(out).map_err(|_| self.error("bad text"))
    }
}

/// Appends `s` as a JSON string, with its quotes.
pub fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let hex = b"0123456789abcdef";
                let n = c as u32 as usize;
                out.push_str("\\u00");
                out.push(hex[n / 16] as char);
                out.push(hex[n % 16] as char);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Appends `value` with no whitespace.
pub fn write(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(n),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push('[');
            let mut first = true;
            for item in items {
                if !first {
                    out.push(',');
                }
                first = false;
                write(out, item);
            }
            out.push(']');
        }
        Value::Object(members) => {
            out.push('{');
            let mut first = true;
            for (k, v) in members {
                if !first {
                    out.push(',');
                }
                first = false;
                write_string(out, k);
                out.push(':');
                write(out, v);
            }
            out.push('}');
        }
    }
}

pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    write(&mut out, value);
    out
}

fn parse_u64(n: &str) -> Option<u64> {
    let mut v: u64 = 0;
    if n.is_empty() {
        return None;
    }
    for b in n.bytes() {
        if !(b'0'..=b'9').contains(&b) {
            return None;
        }
        v = v.checked_mul(10)?.checked_add((b - b'0') as u64)?;
    }
    Some(v)
}

/// The float nearest to a JSON number, close enough for thresholds and scores: digits past the
/// 19th are dropped.
fn parse_f64(n: &str) -> Option<f64> {
    let bytes = n.as_bytes();
    let mut i = 0;
    let negative = bytes.first() == Some(&b'-');
    if negative {
        i = 1;
    }
    let mut mantissa: u64 = 0;
    let mut scale: i32 = 0;
    let mut kept = 0;
    let mut seen_point = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'.' {
            seen_point = true;
        } else if (b'0'..=b'9').contains(&b) {
            if kept < 19 {
                mantissa = mantissa * 10 + (b - b'0') as u64;
                kept += 1;
                if seen_point {
                    scale -= 1;
                }
            } else if !seen_point {
                scale += 1;
            }
        } else {
            break;
        }
        i += 1;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        let mut sign = 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            if bytes[i] == b'-' {
                sign = -1;
            }
            i += 1;
        }
        let mut e: i32 = 0;
        while i < bytes.len() && (b'0'..=b'9').contains(&bytes[i]) {
            if e < 10000 {
                e = e * 10 + (bytes[i] - b'0') as i32;
            }
            i += 1;
        }
        scale += sign * e;
    }
    let mut v = mantissa as f64;
    let ten: f64 = 10.0;
    if scale > 0 {
        for _ in 0..scale.min(400) {
            v *= ten;
        }
    } else {
        for _ in 0..(-scale).min(400) {
            v /= ten;
        }
    }
    Some(if negative { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let text = r#"{"a":[1,-2.5e3,true,false,null],"b":"x\"y\\z\n","c":{},"d":[]}"#;
        let v = parse(text).unwrap();
        assert_eq!(to_string(&v), text);
    }

    #[test]
    fn reads_escapes() {
        let v = parse(r#""\u00e9\ud83d\ude00\t""#).unwrap();
        assert_eq!(v, Value::String("é😀\t".to_string()));
    }

    #[test]
    fn refuses_bad_input() {
        assert!(parse("{").is_err());
        assert!(parse("[1,]").is_err());
        assert!(parse("01").is_err());
        assert!(parse("\"\\ud800\"").is_err());
        assert!(parse("[] x").is_err());
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(parse(&deep).is_err());
        let ok = "[".repeat(100) + &"]".repeat(100);
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn reads_comments_and_numbers() {
        let v = parse_commented("# settings\n{\"n\": 64, # batch\n \"t\": 0.45}").unwrap();
        assert_eq!(v.get("n").and_then(|n| n.as_u64()), Some(64));
        let t = v.get("t").and_then(|n| n.as_f64()).unwrap();
        assert!(t > 0.4499 && t < 0.4501);
    }

    #[test]
    fn finds_a_prefix() {
        let (v, used) = parse_prefix(" {\"a\":1} tail").unwrap();
        assert_eq!(used, 8);
        assert_eq!(v.get("a").and_then(|n| n.as_u64()), Some(1));
    }
}

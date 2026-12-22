pub const MAX_DEPTH: usize = 128;

pub const NESTED_TOO_DEEPLY: &str = "nested too deeply";

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text.as_str()),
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
            Value::Bool(flag) => Some(*flag),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(digits) => parse_u64(digits),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(digits) => approximate_f64(digits),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub at: usize,
    pub reason: &'static str,
}

pub fn parse(text: &str) -> Result<Value, Error> {
    parse_nested(text, MAX_DEPTH)
}

pub fn parse_nested(text: &str, max_depth: usize) -> Result<Value, Error> {
    let mut parser = Parser { bytes: text.as_bytes(), at: 0, max_depth };
    let value = parser.value(0)?;
    parser.skip_whitespace();
    if parser.at != parser.bytes.len() {
        return Err(parser.error("text after the value"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    max_depth: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, reason: &'static str) -> Error {
        Error { at: self.at, reason }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, word: &[u8], reason: &'static str) -> Result<(), Error> {
        if self.bytes[self.at..].starts_with(word) {
            self.at += word.len();
            Ok(())
        } else {
            Err(self.error(reason))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        self.skip_whitespace();
        match self.peek() {
            None => Err(self.error("no value")),
            Some(b'n') => self.expect(b"null", "not a value").map(|_| Value::Null),
            Some(b't') => self.expect(b"true", "not a value").map(|_| Value::Bool(true)),
            Some(b'f') => self.expect(b"false", "not a value").map(|_| Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("not a value")),
        }
    }

    fn open_container(&mut self, depth: usize) -> Result<(), Error> {
        if depth >= self.max_depth {
            return Err(self.error(NESTED_TOO_DEEPLY));
        }
        self.at += 1;
        self.skip_whitespace();
        Ok(())
    }

    fn close_or_continue(&mut self, close: u8, reason: &'static str) -> Result<bool, Error> {
        self.skip_whitespace();
        match self.peek() {
            Some(b',') => {
                self.at += 1;
                Ok(false)
            }
            Some(byte) if byte == close => {
                self.at += 1;
                Ok(true)
            }
            _ => Err(self.error(reason)),
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, Error> {
        self.open_container(depth)?;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            if self.close_or_continue(b']', "expected , or ]")? {
                return Ok(Value::Array(items));
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Error> {
        self.open_container(depth)?;
        let mut members = Vec::new();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Value::Object(members));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a key"));
            }
            let key = self.string()?;
            self.skip_whitespace();
            self.expect(b":", "expected :")?;
            let value = self.value(depth + 1)?;
            members.push((key, value));
            if self.close_or_continue(b'}', "expected , or }")? {
                return Ok(Value::Object(members));
            }
        }
    }

    fn skip_digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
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
        } else if self.skip_digits() == 0 {
            return Err(self.error("bad number"));
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if self.skip_digits() == 0 {
                return Err(self.error("bad number"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.skip_digits() == 0 {
                return Err(self.error("bad number"));
            }
        }
        let text = core::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| self.error("bad number"))?;
        Ok(Value::Number(text.to_string()))
    }

    fn code_unit(&mut self) -> Result<u32, Error> {
        let digits = self.bytes.get(self.at..self.at + 4).ok_or_else(|| self.error("short \\u escape"))?;
        let bytes = core::str::from_utf8(digits).ok().and_then(hex::decode).ok_or_else(|| self.error("bad \\u escape"))?;
        self.at += 4;
        Ok(u32::from(bytes[0]) << 8 | u32::from(bytes[1]))
    }

    fn unicode_escape(&mut self) -> Result<char, Error> {
        const HIGH_SURROGATES: core::ops::Range<u32> = 0xD800..0xDC00;
        const LOW_SURROGATES: core::ops::Range<u32> = 0xDC00..0xE000;
        let mut code_point = self.code_unit()?;
        if HIGH_SURROGATES.contains(&code_point) {
            self.expect(b"\\u", "lone surrogate")?;
            let low = self.code_unit()?;
            if !LOW_SURROGATES.contains(&low) {
                return Err(self.error("lone surrogate"));
            }
            code_point = 0x10000 + ((code_point - HIGH_SURROGATES.start) << 10) + (low - LOW_SURROGATES.start);
        } else if LOW_SURROGATES.contains(&code_point) {
            return Err(self.error("lone surrogate"));
        }
        char::from_u32(code_point).ok_or_else(|| self.error("bad \\u escape"))
    }

    fn string(&mut self) -> Result<String, Error> {
        self.at += 1;
        let mut text: Vec<u8> = Vec::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let Some(escaped) = self.peek() else {
                        return Err(self.error("unterminated string"));
                    };
                    self.at += 1;
                    match escaped {
                        b'"' | b'\\' | b'/' => text.push(escaped),
                        b'b' => text.push(8),
                        b'f' => text.push(12),
                        b'n' => text.push(b'\n'),
                        b'r' => text.push(b'\r'),
                        b't' => text.push(b'\t'),
                        b'u' => {
                            let character = self.unicode_escape()?;
                            let mut encoded = [0u8; 4];
                            text.extend_from_slice(character.encode_utf8(&mut encoded).as_bytes());
                        }
                        _ => return Err(self.error("bad escape")),
                    }
                }
                0..=0x1f => return Err(self.error("control character in string")),
                _ => text.push(byte),
            }
        }
        String::from_utf8(text).map_err(|_| self.error("bad text"))
    }
}

pub fn write_string(output: &mut String, text: &str) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                output.push_str("\\u00");
                output.push_str(&hex::encode(&[control as u8]));
            }
            other => output.push(other),
        }
    }
    output.push('"');
}

pub fn write(output: &mut String, value: &Value) {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(true) => output.push_str("true"),
        Value::Bool(false) => output.push_str("false"),
        Value::Number(digits) => output.push_str(digits),
        Value::String(text) => write_string(output, text),
        Value::Array(items) => {
            output.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    output.push(',');
                }
                write(output, item);
            }
            output.push(']');
        }
        Value::Object(members) => {
            output.push('{');
            for (i, (key, member)) in members.iter().enumerate() {
                if i > 0 {
                    output.push(',');
                }
                write_string(output, key);
                output.push(':');
                write(output, member);
            }
            output.push('}');
        }
    }
}

pub fn to_string(value: &Value) -> String {
    let mut output = String::new();
    write(&mut output, value);
    output
}

fn parse_u64(digits: &str) -> Option<u64> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.bytes().try_fold(0u64, |value, byte| value.checked_mul(10)?.checked_add((byte - b'0') as u64))
}

fn approximate_f64(number: &str) -> Option<f64> {
    const SIGNIFICANT_DIGITS_KEPT: u32 = 19;
    const MAX_EXPONENT_READ: i32 = 10000;
    const MAX_DECIMAL_SHIFT: i32 = 400;
    let bytes = number.as_bytes();
    let negative = bytes.first() == Some(&b'-');
    let mut i = usize::from(negative);
    let mut mantissa: u64 = 0;
    let mut decimal_exponent: i32 = 0;
    let mut digits_kept = 0;
    let mut after_point = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'.' {
            after_point = true;
        } else if byte.is_ascii_digit() {
            if digits_kept < SIGNIFICANT_DIGITS_KEPT {
                mantissa = mantissa * 10 + (byte - b'0') as u64;
                digits_kept += 1;
                if after_point {
                    decimal_exponent -= 1;
                }
            } else if !after_point {
                decimal_exponent += 1;
            }
        } else {
            break;
        }
        i += 1;
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        i += 1;
        let mut sign = 1;
        if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
            if bytes[i] == b'-' {
                sign = -1;
            }
            i += 1;
        }
        let mut exponent: i32 = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            if exponent < MAX_EXPONENT_READ {
                exponent = exponent * 10 + (bytes[i] - b'0') as i32;
            }
            i += 1;
        }
        decimal_exponent += sign * exponent;
    }
    let mut magnitude = mantissa as f64;
    if decimal_exponent > 0 {
        for _ in 0..decimal_exponent.min(MAX_DECIMAL_SHIFT) {
            magnitude *= 10.0;
        }
    } else {
        for _ in 0..(-decimal_exponent).min(MAX_DECIMAL_SHIFT) {
            magnitude /= 10.0;
        }
    }
    Some(if negative { -magnitude } else { magnitude })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_back_what_it_parsed() {
        let text = r#"{"a":[1,-2.5e3,true,false,null],"b":"x\"y\\z\n","c":{},"d":[]}"#;
        let value = parse(text).unwrap();
        assert_eq!(to_string(&value), text);
    }

    #[test]
    fn reads_escapes_and_surrogate_pairs() {
        let value = parse(r#""\u00e9\ud83d\ude00\t""#).unwrap();
        assert_eq!(value, Value::String("é😀\t".to_string()));
    }

    #[test]
    fn escapes_control_characters() {
        let mut output = String::new();
        write_string(&mut output, "a\u{1}b");
        assert_eq!(output, r#""a\u0001b""#);
    }

    #[test]
    fn refuses_bad_input() {
        assert!(parse("{").is_err());
        assert!(parse("[1,]").is_err());
        assert!(parse("01").is_err());
        assert!(parse("\"\\ud800\"").is_err());
        assert!(parse("\"\\u12\"").is_err());
        assert!(parse("[] x").is_err());
        let too_deep = "[".repeat(200) + &"]".repeat(200);
        assert_eq!(parse(&too_deep).unwrap_err().reason, NESTED_TOO_DEEPLY);
        let deep_enough = "[".repeat(100) + &"]".repeat(100);
        assert!(parse(&deep_enough).is_ok());
    }

    #[test]
    fn reads_numbers() {
        let value = parse("{\"n\": 64, \"t\": 0.45, \"big\": 18446744073709551616}").unwrap();
        assert_eq!(value.get("n").and_then(Value::as_u64), Some(64));
        let threshold = value.get("t").and_then(Value::as_f64).unwrap();
        assert!(threshold > 0.4499 && threshold < 0.4501);
        assert_eq!(value.get("big").and_then(Value::as_u64), None);
    }
}

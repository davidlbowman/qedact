const MAX_DEPTH: usize = json::MAX_DEPTH;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScalarKind {
    Key,
    Text,
    Number,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scalar {
    pub start: usize,
    pub end: usize,
    pub kind: ScalarKind,
    pub under_sensitive_key: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JsonShape {
    pub scalars: Vec<Scalar>,
    escapes: Vec<(usize, usize)>,
}

impl JsonShape {
    pub fn scalar_at(&self, start: usize, end: usize) -> Option<&Scalar> {
        self.scalars.iter().find(|scalar| scalar.start <= start && end <= scalar.end)
    }

    pub fn is_inside_text(&self, start: usize, end: usize) -> bool {
        self.scalar_at(start, end).is_some_and(|scalar| scalar.kind != ScalarKind::Number)
    }

    fn widen_past_escapes(&self, start: usize, end: usize) -> (usize, usize) {
        let mut widened = (start, end);
        for &(escape_start, escape_end) in &self.escapes {
            if escape_start < widened.0 && widened.0 < escape_end {
                widened.0 = escape_start;
            }
            if escape_start < widened.1 && widened.1 < escape_end {
                widened.1 = escape_end;
            }
        }
        widened
    }

    pub fn clamp(&self, start: usize, end: usize) -> Vec<(usize, usize)> {
        let mut pieces = Vec::new();
        for scalar in self.scalars.iter().filter(|scalar| scalar.start < end && start < scalar.end) {
            match scalar.kind {
                ScalarKind::Number => {
                    pieces.push((scalar.start, scalar.end));
                    continue;
                }
                ScalarKind::Key if start < scalar.start || scalar.end < end => continue,
                _ => {}
            }
            let (clamped_start, clamped_end) = self.widen_past_escapes(start.max(scalar.start), end.min(scalar.end));
            if clamped_start < clamped_end {
                pieces.push((clamped_start, clamped_end));
            }
        }
        pieces
    }
}

pub fn looks_like_json(text: &str) -> bool {
    let trimmed = text.trim();
    (trimmed.starts_with('{') && trimmed.ends_with('}')) || (trimmed.starts_with('[') && trimmed.ends_with(']'))
}

pub fn shape_of(text: &str, is_sensitive_key: &dyn Fn(&str) -> bool) -> Option<JsonShape> {
    if !looks_like_json(text) {
        return None;
    }
    let mut lexer = Lexer { text, bytes: text.as_bytes(), at: 0, scalars: Vec::new(), escapes: Vec::new(), is_sensitive_key };
    lexer.value(false, 0)?;
    lexer.skip_whitespace();
    if lexer.at != lexer.bytes.len() {
        return None;
    }
    Some(JsonShape { scalars: lexer.scalars, escapes: lexer.escapes })
}

pub fn decode_literal(interior: &str) -> String {
    match json::parse(&format!("\"{interior}\"")) {
        Ok(json::Value::String(decoded)) => decoded,
        _ => interior.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Escape {
    decoded: (usize, usize),
    raw: (usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedLiteral {
    pub text: String,
    escapes: Vec<Escape>,
}

fn escape_length(raw: &str) -> usize {
    let is_unicode = raw.as_bytes().get(1) == Some(&b'u');
    let is_pair = is_unicode && raw.get(6..8) == Some("\\u") && raw.get(2..3).is_some_and(|digit| digit.eq_ignore_ascii_case("d"));
    match (is_unicode, is_pair) {
        (_, true) if raw.len() >= 12 && decode_literal(&raw[..12]) != raw[..12] => 12,
        (true, _) => 6,
        _ => 2,
    }
}

pub fn decode_with_escapes(raw: &str) -> DecodedLiteral {
    let mut decoded = DecodedLiteral { text: String::with_capacity(raw.len()), escapes: Vec::new() };
    let mut at = 0;
    while let Some(plain) = raw[at..].find('\\') {
        let start = at + plain;
        let end = (start + escape_length(&raw[start..])).min(raw.len());
        decoded.text.push_str(&raw[at..start]);
        let decoded_start = decoded.text.len();
        decoded.text.push_str(&decode_literal(&raw[start..end]));
        decoded.escapes.push(Escape { decoded: (decoded_start, decoded.text.len()), raw: (start, end) });
        at = end;
    }
    decoded.text.push_str(&raw[at..]);
    decoded
}

impl DecodedLiteral {
    pub fn to_raw(&self, start: usize, end: usize) -> (usize, usize) {
        let after = |escape: &Escape, offset: usize| escape.raw.1 + offset - escape.decoded.1;
        let raw_start = match self.escapes.iter().rev().find(|escape| escape.decoded.0 <= start) {
            Some(escape) if start < escape.decoded.1 => escape.raw.0,
            Some(escape) => after(escape, start),
            None => start,
        };
        let raw_end = match self.escapes.iter().rev().find(|escape| escape.decoded.0 < end) {
            Some(escape) if end < escape.decoded.1 => escape.raw.1,
            Some(escape) => after(escape, end),
            None => end,
        };
        (raw_start, raw_end)
    }
}

pub fn escape_for_literal(text: &str) -> String {
    let mut quoted = String::new();
    json::write_string(&mut quoted, text);
    quoted[1..quoted.len() - 1].to_string()
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    scalars: Vec<Scalar>,
    escapes: Vec<(usize, usize)>,
    is_sensitive_key: &'a dyn Fn(&str) -> bool,
}

impl<'a> Lexer<'a> {
    fn skip_whitespace(&mut self) {
        while self.at < self.bytes.len() && matches!(self.bytes[self.at], b' ' | b'\t' | b'\n' | b'\r') {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        self.skip_whitespace();
        if self.peek() == Some(byte) {
            self.at += 1;
            Some(())
        } else {
            None
        }
    }

    fn value(&mut self, under_sensitive_key: bool, depth: usize) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.skip_whitespace();
        match self.peek()? {
            b'{' => self.object(under_sensitive_key, depth),
            b'[' => self.array(under_sensitive_key, depth),
            b'"' => {
                let (start, end) = self.string_literal()?;
                self.scalars.push(Scalar { start, end, kind: ScalarKind::Text, under_sensitive_key });
                Some(())
            }
            b'-' | b'0'..=b'9' => {
                let start = self.at;
                while self.peek().is_some_and(|byte| byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.at += 1;
                }
                self.scalars.push(Scalar { start, end: self.at, kind: ScalarKind::Number, under_sensitive_key });
                Some(())
            }
            _ => self.word(),
        }
    }

    fn word(&mut self) -> Option<()> {
        for word in ["true", "false", "null"] {
            if self.bytes[self.at..].starts_with(word.as_bytes()) {
                self.at += word.len();
                return Some(());
            }
        }
        None
    }

    fn object(&mut self, under_sensitive_key: bool, depth: usize) -> Option<()> {
        self.at += 1;
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Some(());
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return None;
            }
            let (start, end) = self.string_literal()?;
            self.scalars.push(Scalar { start, end, kind: ScalarKind::Key, under_sensitive_key });
            let key = decode_literal(&self.text[start..end]);
            self.expect(b':')?;
            self.value(under_sensitive_key || (self.is_sensitive_key)(&key), depth + 1)?;
            self.skip_whitespace();
            match self.peek()? {
                b',' => self.at += 1,
                b'}' => {
                    self.at += 1;
                    return Some(());
                }
                _ => return None,
            }
        }
    }

    fn array(&mut self, under_sensitive_key: bool, depth: usize) -> Option<()> {
        self.at += 1;
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Some(());
        }
        loop {
            self.value(under_sensitive_key, depth + 1)?;
            self.skip_whitespace();
            match self.peek()? {
                b',' => self.at += 1,
                b']' => {
                    self.at += 1;
                    return Some(());
                }
                _ => return None,
            }
        }
    }

    fn string_literal(&mut self) -> Option<(usize, usize)> {
        self.at += 1;
        let start = self.at;
        loop {
            match self.peek()? {
                b'"' => {
                    let end = self.at;
                    self.at += 1;
                    return Some((start, end));
                }
                b'\\' => {
                    let length = match self.bytes.get(self.at + 1)? {
                        b'u' if self.bytes.get(self.at + 2..self.at + 6)?.iter().all(u8::is_ascii_hexdigit) => 6,
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => 2,
                        _ => return None,
                    };
                    self.escapes.push((self.at, self.at + length));
                    self.at += length;
                }
                control if control < 0x20 => return None,
                _ => self.at += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_scalar_and_what_lies_under_sensitive_keys() {
        let text = r#"{"name": "Ada \"A\" Okafor", "mrn": 48213977, "patient": {"dob": "1961-03-04", "tags": ["x"]}, "ok": true}"#;
        let shape = shape_of(text, &|key| key == "patient").unwrap();
        let values: Vec<(&str, ScalarKind, bool)> = shape.scalars.iter().map(|scalar| (&text[scalar.start..scalar.end], scalar.kind, scalar.under_sensitive_key)).collect();
        assert!(values.contains(&("Ada \\\"A\\\" Okafor", ScalarKind::Text, false)), "{values:?}");
        assert!(values.contains(&("48213977", ScalarKind::Number, false)));
        assert!(values.contains(&("1961-03-04", ScalarKind::Text, true)));
        assert!(values.contains(&("x", ScalarKind::Text, true)));
        assert!(values.contains(&("ok", ScalarKind::Key, false)));
        assert!(shape_of("not json", &|_| false).is_none());
        assert!(shape_of("{\"a\": 1,}", &|_| false).is_none());
        for escape in ["\\é", "\\u12é", "\\u12", "\\x"] {
            assert!(shape_of(&format!("{{\"a\": \"{escape}\"}}"), &|_| false).is_none(), "{escape}");
        }
    }

    #[test]
    fn clamps_a_span_to_the_insides_of_literals_without_splitting_an_escape() {
        let text = r#"{"a": "Ada\"s", "b": "Okafor"}"#;
        let shape = shape_of(text, &|_| false).unwrap();
        let quote = text.find("\\\"").unwrap();
        let across = shape.clamp(quote + 1, text.find("Okafor").unwrap() + 3);
        let pieces: Vec<&str> = across.iter().map(|&(start, end)| &text[start..end]).collect();
        assert_eq!(pieces, vec!["\\\"s", "Oka"]);
        assert_eq!(decode_literal("Ada\\\"s"), "Ada\"s");
        assert_eq!(escape_for_literal("say \"hi\""), "say \\\"hi\\\"");
    }
}

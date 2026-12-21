//! TOML 1.0, as configuration files use it, read into [`json::Value`]s: tables (`[a.b]`),
//! arrays of tables (`[[a]]`), bare, quoted and dotted keys, basic and literal strings (not the
//! multi-line forms), integers, floats, booleans, arrays and inline tables. Dates are refused, as
//! is a key defined twice. A number keeps its text, as JSON's do.

use json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub line: usize,
    pub reason: String,
}

pub fn parse(text: &str) -> Result<Value, Error> {
    let mut p = Parser { bytes: text.as_bytes(), at: 0, line: 1 };
    let mut root = Value::Object(Vec::new());
    // The path of the table that key-value lines go into, and whether its last part is an array
    // of tables, whose last element is meant.
    let mut current: Vec<String> = Vec::new();
    let mut tables: Vec<Vec<String>> = Vec::new();
    loop {
        p.blank();
        match p.peek() {
            None => return Ok(root),
            Some(b'[') => {
                p.at += 1;
                let array = p.peek() == Some(b'[');
                if array {
                    p.at += 1;
                }
                p.space();
                let path = p.key_path()?;
                p.space();
                p.expect(b']')?;
                if array {
                    p.expect(b']')?;
                }
                p.end_of_line()?;
                if array {
                    let parent = table_at(&mut root, &path[..path.len() - 1], p.line)?;
                    let last = &path[path.len() - 1];
                    match lookup(parent, last) {
                        None => insert(parent, last, Value::Array(vec![Value::Object(Vec::new())])),
                        Some(Value::Array(items)) => items.push(Value::Object(Vec::new())),
                        Some(_) => return Err(p.error(&format!("{last} is not an array of tables"))),
                    }
                } else {
                    if tables.contains(&path) {
                        return Err(p.error(&format!("table [{}] is defined twice", path.join("."))));
                    }
                    tables.push(path.clone());
                    table_at(&mut root, &path, p.line)?;
                }
                current = path;
            }
            Some(_) => {
                let path = p.key_path()?;
                p.space();
                p.expect(b'=')?;
                p.space();
                let value = p.value()?;
                p.end_of_line()?;
                let line = p.line;
                let mut full = current.clone();
                full.extend_from_slice(&path[..path.len() - 1]);
                let table = table_at(&mut root, &full, line)?;
                let key = &path[path.len() - 1];
                if lookup(table, key).is_some() {
                    return Err(Error { line, reason: format!("{key} is defined twice") });
                }
                insert(table, key, value);
            }
        }
    }
}

fn lookup<'a>(table: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match table {
        Value::Object(members) => {
            for (k, v) in members.iter_mut() {
                if k == key {
                    return Some(v);
                }
            }
            None
        }
        _ => None,
    }
}

fn insert(table: &mut Value, key: &str, value: Value) {
    if let Value::Object(members) = table {
        members.push((key.to_string(), value));
    }
}

/// The table at `path`, made if it isn't there. A part that is an array of tables means its
/// last element.
fn table_at<'a>(root: &'a mut Value, path: &[String], line: usize) -> Result<&'a mut Value, Error> {
    let mut table = root;
    for part in path {
        if lookup(table, part).is_none() {
            insert(table, part, Value::Object(Vec::new()));
        }
        let next = lookup(table, part).unwrap();
        table = match next {
            Value::Array(items) if matches!(items.last(), Some(Value::Object(_))) => items.last_mut().unwrap(),
            Value::Object(_) => next,
            _ => return Err(Error { line, reason: format!("{part} is not a table") }),
        };
    }
    Ok(table)
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    line: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, reason: &str) -> Error {
        Error { line: self.line, reason: reason.to_string() }
    }

    fn peek(&self) -> Option<u8> {
        if self.at < self.bytes.len() { Some(self.bytes[self.at]) } else { None }
    }

    fn expect(&mut self, b: u8) -> Result<(), Error> {
        if self.peek() == Some(b) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(&format!("expected {}", b as char)))
        }
    }

    /// Spaces and tabs.
    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ') | Some(b'\t')) {
            self.at += 1;
        }
    }

    fn comment(&mut self) {
        if self.peek() == Some(b'#') {
            while !matches!(self.peek(), None | Some(b'\n')) {
                self.at += 1;
            }
        }
    }

    /// Whitespace, comments and line ends.
    fn blank(&mut self) {
        loop {
            self.space();
            self.comment();
            match self.peek() {
                Some(b'\n') => {
                    self.at += 1;
                    self.line += 1;
                }
                Some(b'\r') if self.bytes.get(self.at + 1) == Some(&b'\n') => self.at += 1,
                _ => return,
            }
        }
    }

    fn end_of_line(&mut self) -> Result<(), Error> {
        self.space();
        self.comment();
        if self.peek() == Some(b'\r') {
            self.at += 1;
        }
        match self.peek() {
            None => Ok(()),
            Some(b'\n') => {
                self.at += 1;
                self.line += 1;
                Ok(())
            }
            _ => Err(self.error("expected the end of the line")),
        }
    }

    fn key_path(&mut self) -> Result<Vec<String>, Error> {
        let mut path = vec![self.key()?];
        loop {
            self.space();
            if self.peek() != Some(b'.') {
                return Ok(path);
            }
            self.at += 1;
            self.space();
            path.push(self.key()?);
        }
    }

    fn key(&mut self) -> Result<String, Error> {
        match self.peek() {
            Some(b'"') => self.basic_string(),
            Some(b'\'') => self.literal_string(),
            _ => {
                let start = self.at;
                while let Some(b) = self.peek() {
                    if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                if self.at == start {
                    return Err(self.error("expected a key"));
                }
                Ok(String::from_utf8_lossy(&self.bytes[start..self.at]).to_string())
            }
        }
    }

    fn value(&mut self) -> Result<Value, Error> {
        match self.peek() {
            Some(b'"') => {
                if self.bytes[self.at..].starts_with(b"\"\"\"") {
                    return Err(self.error("multi-line strings aren't supported"));
                }
                self.basic_string().map(Value::String)
            }
            Some(b'\'') => {
                if self.bytes[self.at..].starts_with(b"'''") {
                    return Err(self.error("multi-line strings aren't supported"));
                }
                self.literal_string().map(Value::String)
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.blank();
                    if self.peek() == Some(b']') {
                        self.at += 1;
                        return Ok(Value::Array(items));
                    }
                    items.push(self.value()?);
                    self.blank();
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
                self.at += 1;
                let mut table = Value::Object(Vec::new());
                self.space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(table);
                }
                loop {
                    self.space();
                    let path = self.key_path()?;
                    self.space();
                    self.expect(b'=')?;
                    self.space();
                    let value = self.value()?;
                    let line = self.line;
                    let inner = table_at(&mut table, &path[..path.len() - 1], line)?;
                    let key = &path[path.len() - 1];
                    if lookup(inner, key).is_some() {
                        return Err(self.error(&format!("{key} is defined twice")));
                    }
                    insert(inner, key, value);
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(table);
                        }
                        _ => return Err(self.error("expected , or }")),
                    }
                }
            }
            Some(b't') if self.bytes[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok(Value::Bool(true))
            }
            Some(b'f') if self.bytes[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok(Value::Bool(false))
            }
            Some(_) => self.number(),
            None => Err(self.error("expected a value")),
        }
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.at;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.' || b == b'_' {
                self.at += 1;
            } else {
                break;
            }
        }
        let raw: String = String::from_utf8_lossy(&self.bytes[start..self.at]).chars().filter(|c| *c != '_').collect();
        let text = raw.strip_prefix('+').unwrap_or(&raw);
        // TOML allows leading zeros nowhere, as JSON doesn't; JSON's grammar checks the rest.
        match json::parse(text) {
            Ok(Value::Number(n)) => Ok(Value::Number(n)),
            _ => Err(self.error(&format!("{raw} is not a value that this reader takes"))),
        }
    }

    fn basic_string(&mut self) -> Result<String, Error> {
        let start = self.at;
        self.at += 1;
        loop {
            match self.peek() {
                None | Some(b'\n') => return Err(self.error("unterminated string")),
                Some(b'\\') => self.at += 2,
                Some(b'"') => {
                    self.at += 1;
                    break;
                }
                Some(_) => self.at += 1,
            }
        }
        if self.at > self.bytes.len() {
            return Err(self.error("unterminated string"));
        }
        // TOML's escapes are JSON's, but for \e, \xHH and \UHHHHHHHH, which are refused.
        let text = String::from_utf8_lossy(&self.bytes[start..self.at]).to_string();
        match json::parse(&text) {
            Ok(Value::String(s)) => Ok(s),
            _ => Err(self.error("bad string")),
        }
    }

    fn literal_string(&mut self) -> Result<String, Error> {
        self.at += 1;
        let start = self.at;
        loop {
            match self.peek() {
                None | Some(b'\n') => return Err(self.error("unterminated string")),
                Some(b'\'') => break,
                Some(_) => self.at += 1,
            }
        }
        let s = core::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| self.error("string is not UTF-8"))?.to_string();
        self.at += 1;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_config() {
        let text = r#"
# comment
title = "qedact" # trailing
[keys]
redact = [
    # a pattern
    '(?i)address',
    "enduser\\..*",
]
[detect]
score_threshold = 0.4
min_length = 3
on = true
[detect.entity_thresholds]
URL = 0.6
[[models]]
name = "a"
labels = { PER = "PERSON", "B" = 'x' }
[[models]]
name = "b"
"#;
        let v = parse(text).unwrap();
        assert_eq!(v.get("title").and_then(|t| t.as_str()), Some("qedact"));
        let redact = v.get("keys").and_then(|k| k.get("redact")).and_then(|r| r.as_array()).unwrap();
        assert_eq!(redact[0].as_str(), Some("(?i)address"));
        assert_eq!(redact[1].as_str(), Some("enduser\\..*"));
        let detect = v.get("detect").unwrap();
        assert_eq!(detect.get("min_length").and_then(|n| n.as_u64()), Some(3));
        assert_eq!(detect.get("on").and_then(|b| b.as_bool()), Some(true));
        let url = detect.get("entity_thresholds").and_then(|t| t.get("URL")).and_then(|n| n.as_f64()).unwrap();
        assert!(url > 0.59 && url < 0.61);
        let models = v.get("models").and_then(|m| m.as_array()).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].get("labels").and_then(|l| l.get("PER")).and_then(|p| p.as_str()), Some("PERSON"));
        assert_eq!(models[1].get("name").and_then(|n| n.as_str()), Some("b"));
    }

    #[test]
    fn refuses_what_it_does_not_take() {
        assert!(parse("a = 1\na = 2").is_err());
        assert!(parse("[t]\n[t]").is_err());
        assert!(parse("a = 1979-05-27").is_err());
        assert!(parse("a = \"\"\"x\"\"\"").is_err());
        assert!(parse("a = 01").is_err());
        assert!(parse("a = 1 b = 2").is_err());
        assert_eq!(parse("a = 1 b").unwrap_err().line, 1);
        assert!(parse("a = 'x\nb = 1").is_err());
    }

    #[test]
    fn reads_dotted_keys() {
        let v = parse("a.b = 1\n[x.y]\nz.w = 'q'").unwrap();
        assert_eq!(v.get("a").and_then(|a| a.get("b")).and_then(|b| b.as_u64()), Some(1));
        assert_eq!(v.get("x").and_then(|x| x.get("y")).and_then(|y| y.get("z")).and_then(|z| z.get("w")).and_then(|w| w.as_str()), Some("q"));
        assert_eq!(parse("n = 1_000").unwrap().get("n").and_then(|n| n.as_u64()), Some(1000));
    }
}

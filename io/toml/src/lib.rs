use json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub line: usize,
    pub reason: String,
}

pub fn parse(text: &str) -> Result<Value, Error> {
    let mut parser = Parser { bytes: text.as_bytes(), at: 0, line: 1 };
    let mut root = Value::Object(Vec::new());
    let mut current_table: Vec<String> = Vec::new();
    let mut defined_tables: Vec<Vec<String>> = Vec::new();
    loop {
        parser.skip_blank_lines();
        match parser.peek() {
            None => return Ok(root),
            Some(b'[') => {
                let (path, is_array_of_tables) = parser.table_header()?;
                if is_array_of_tables {
                    let (parent_path, name) = split_last(&path);
                    let parent = table_at_path(&mut root, parent_path, parser.line)?;
                    match member_mut(parent, name) {
                        None => add_member(parent, name, Value::Array(vec![Value::Object(Vec::new())])),
                        Some(Value::Array(items)) => items.push(Value::Object(Vec::new())),
                        Some(_) => return Err(parser.error(&format!("{name} is not an array of tables"))),
                    }
                } else {
                    if defined_tables.contains(&path) {
                        return Err(parser.error(&format!("table [{}] is defined twice", path.join("."))));
                    }
                    defined_tables.push(path.clone());
                    table_at_path(&mut root, &path, parser.line)?;
                }
                current_table = path;
            }
            Some(_) => {
                let (key_path, value) = parser.key_value()?;
                parser.end_of_line()?;
                let mut full_path = current_table.clone();
                full_path.extend(key_path);
                define(&mut root, &full_path, value, parser.line)?;
            }
        }
    }
}

fn split_last(path: &[String]) -> (&[String], &str) {
    let (last, parents) = path.split_last().expect("a key path has at least one key");
    (parents, last)
}

fn member_mut<'a>(table: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match table {
        Value::Object(members) => members.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value),
        _ => None,
    }
}

fn add_member(table: &mut Value, key: &str, value: Value) {
    if let Value::Object(members) = table {
        members.push((key.to_string(), value));
    }
}

fn define(root: &mut Value, path: &[String], value: Value, line: usize) -> Result<(), Error> {
    let (table_path, key) = split_last(path);
    let table = table_at_path(root, table_path, line)?;
    if member_mut(table, key).is_some() {
        return Err(Error { line, reason: format!("{key} is defined twice") });
    }
    add_member(table, key, value);
    Ok(())
}

fn table_at_path<'a>(root: &'a mut Value, path: &[String], line: usize) -> Result<&'a mut Value, Error> {
    let mut table = root;
    for name in path {
        if member_mut(table, name).is_none() {
            add_member(table, name, Value::Object(Vec::new()));
        }
        let member = member_mut(table, name).expect("the member was just added");
        table = match member {
            Value::Array(items) if matches!(items.last(), Some(Value::Object(_))) => items.last_mut().expect("the array is not empty"),
            Value::Object(_) => member,
            _ => return Err(Error { line, reason: format!("{name} is not a table") }),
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
        self.bytes.get(self.at).copied()
    }

    fn rest_starts_with(&self, prefix: &[u8]) -> bool {
        self.bytes[self.at..].starts_with(prefix)
    }

    fn expect(&mut self, expected: u8) -> Result<(), Error> {
        if self.peek() == Some(expected) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(&format!("expected {}", expected as char)))
        }
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }

    fn skip_comment(&mut self) {
        if self.peek() == Some(b'#') {
            while !matches!(self.peek(), None | Some(b'\n')) {
                self.at += 1;
            }
        }
    }

    fn skip_blank_lines(&mut self) {
        loop {
            self.skip_spaces();
            self.skip_comment();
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
        self.skip_spaces();
        self.skip_comment();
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

    fn table_header(&mut self) -> Result<(Vec<String>, bool), Error> {
        self.expect(b'[')?;
        let is_array_of_tables = self.peek() == Some(b'[');
        if is_array_of_tables {
            self.at += 1;
        }
        self.skip_spaces();
        let path = self.key_path()?;
        self.skip_spaces();
        self.expect(b']')?;
        if is_array_of_tables {
            self.expect(b']')?;
        }
        self.end_of_line()?;
        Ok((path, is_array_of_tables))
    }

    fn key_value(&mut self) -> Result<(Vec<String>, Value), Error> {
        let path = self.key_path()?;
        self.skip_spaces();
        self.expect(b'=')?;
        self.skip_spaces();
        let value = self.value()?;
        Ok((path, value))
    }

    fn key_path(&mut self) -> Result<Vec<String>, Error> {
        let mut path = vec![self.key()?];
        loop {
            self.skip_spaces();
            if self.peek() != Some(b'.') {
                return Ok(path);
            }
            self.at += 1;
            self.skip_spaces();
            path.push(self.key()?);
        }
    }

    fn key(&mut self) -> Result<String, Error> {
        match self.peek() {
            Some(b'"') => self.basic_string(),
            Some(b'\'') => self.literal_string(),
            _ => {
                let start = self.at;
                while matches!(self.peek(), Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
                    self.at += 1;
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
            Some(b'"') if self.rest_starts_with(b"\"\"\"") => Err(self.error("multi-line strings aren't supported")),
            Some(b'\'') if self.rest_starts_with(b"'''") => Err(self.error("multi-line strings aren't supported")),
            Some(b'"') => self.basic_string().map(Value::String),
            Some(b'\'') => self.literal_string().map(Value::String),
            Some(b'[') => self.array(),
            Some(b'{') => self.inline_table(),
            Some(b't') if self.rest_starts_with(b"true") => {
                self.at += 4;
                Ok(Value::Bool(true))
            }
            Some(b'f') if self.rest_starts_with(b"false") => {
                self.at += 5;
                Ok(Value::Bool(false))
            }
            Some(_) => self.number(),
            None => Err(self.error("expected a value")),
        }
    }

    fn array(&mut self) -> Result<Value, Error> {
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip_blank_lines();
            if self.peek() == Some(b']') {
                self.at += 1;
                return Ok(Value::Array(items));
            }
            items.push(self.value()?);
            self.skip_blank_lines();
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

    fn inline_table(&mut self) -> Result<Value, Error> {
        self.at += 1;
        let mut table = Value::Object(Vec::new());
        self.skip_spaces();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(table);
        }
        loop {
            self.skip_spaces();
            let (path, value) = self.key_value()?;
            define(&mut table, &path, value, self.line)?;
            self.skip_spaces();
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

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.at;
        while matches!(self.peek(), Some(byte) if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.' | b'_')) {
            self.at += 1;
        }
        let written: String = String::from_utf8_lossy(&self.bytes[start..self.at]).chars().filter(|character| *character != '_').collect();
        let unsigned = written.strip_prefix('+').unwrap_or(&written);
        match json::parse(unsigned) {
            Ok(Value::Number(digits)) => Ok(Value::Number(digits)),
            _ => Err(self.error(&format!("{written} is not a value that this reader takes"))),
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
        let quoted_with_json_escapes = String::from_utf8_lossy(&self.bytes[start..self.at]).to_string();
        match json::parse(&quoted_with_json_escapes) {
            Ok(Value::String(text)) => Ok(text),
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
        let text = core::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| self.error("string is not UTF-8"))?.to_string();
        self.at += 1;
        Ok(text)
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
        let config = parse(text).unwrap();
        assert_eq!(config.get("title").and_then(Value::as_str), Some("qedact"));
        let redact = config.get("keys").and_then(|keys| keys.get("redact")).and_then(Value::as_array).unwrap();
        assert_eq!(redact[0].as_str(), Some("(?i)address"));
        assert_eq!(redact[1].as_str(), Some("enduser\\..*"));
        let detect = config.get("detect").unwrap();
        assert_eq!(detect.get("min_length").and_then(Value::as_u64), Some(3));
        assert_eq!(detect.get("on").and_then(Value::as_bool), Some(true));
        let url = detect.get("entity_thresholds").and_then(|thresholds| thresholds.get("URL")).and_then(Value::as_f64).unwrap();
        assert!(url > 0.59 && url < 0.61);
        let models = config.get("models").and_then(Value::as_array).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].get("labels").and_then(|labels| labels.get("PER")).and_then(Value::as_str), Some("PERSON"));
        assert_eq!(models[1].get("name").and_then(Value::as_str), Some("b"));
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
        assert!(parse("t = { a = 1, a = 2 }").is_err());
    }

    #[test]
    fn reads_dotted_keys() {
        let config = parse("a.b = 1\n[x.y]\nz.w = 'q'").unwrap();
        assert_eq!(config.get("a").and_then(|a| a.get("b")).and_then(Value::as_u64), Some(1));
        let nested = config.get("x").and_then(|x| x.get("y")).and_then(|y| y.get("z")).and_then(|z| z.get("w"));
        assert_eq!(nested.and_then(Value::as_str), Some("q"));
        assert_eq!(parse("n = 1_000").unwrap().get("n").and_then(Value::as_u64), Some(1000));
    }
}

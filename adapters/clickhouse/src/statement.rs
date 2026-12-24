const FORMATS: [&str; 4] = ["JSONEachRow", "JSONLines", "NDJSON", "JSONL"];

pub const UNREADABLE: &str = "the query isn't one qedact can read";
pub const NOT_AN_INSERT: &str = "qedact forwards only INSERT INTO table FORMAT JSONEachRow; send other statements to ClickHouse directly";
pub const NOT_ROWS: &str = "qedact can't read this kind of INSERT, so it wasn't forwarded: only rows sent with FORMAT JSONEachRow, or its aliases JSONLines, NDJSON and JSONL";
pub const NOT_THIS_FORMAT: &str = "qedact can't read this format, so nothing was forwarded: send FORMAT JSONEachRow, or its aliases JSONLines, NDJSON and JSONL, spelled just so";

#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub database: Option<String>,
    pub table: String,
    pub columns: Vec<String>,
    pub settings: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token<'text> {
    Word(&'text str),
    Name(String),
    Text(String),
    Mark(u8),
}

struct Lexer<'text> {
    text: &'text str,
    at: usize,
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte == b'+'
}

impl<'text> Lexer<'text> {
    fn rest(&self) -> &'text [u8] {
        &self.text.as_bytes()[self.at..]
    }

    fn skip_line(&mut self) {
        let rest = self.rest();
        self.at += rest.iter().position(|&byte| byte == b'\n').map_or(rest.len(), |end| end + 1);
    }

    fn skip_nested_comment(&mut self) -> Result<(), &'static str> {
        let mut depth = 0;
        loop {
            let rest = self.rest();
            if rest.starts_with(b"/*") {
                depth += 1;
                self.at += 2;
            } else if rest.starts_with(b"*/") {
                depth -= 1;
                self.at += 2;
                if depth == 0 {
                    return Ok(());
                }
            } else if rest.is_empty() {
                return Err(UNREADABLE);
            } else {
                self.at += 1;
            }
        }
    }

    fn skip_blanks(&mut self) -> Result<(), &'static str> {
        loop {
            let rest = self.rest();
            if rest.first().is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)) {
                self.at += 1;
            } else if [b"--".as_slice(), b"#!", b"# ", b"//"].iter().any(|start| rest.starts_with(start)) {
                self.skip_line();
            } else if rest.starts_with(b"/*") {
                self.skip_nested_comment()?;
            } else {
                return Ok(());
            }
        }
    }

    fn quoted(&mut self, quote: u8) -> Result<String, &'static str> {
        self.at += 1;
        let mut value = Vec::new();
        loop {
            let rest = self.rest();
            match (rest.first(), rest.get(1)) {
                (Some(&byte), Some(&next)) if byte == quote && next == quote => {
                    value.push(quote);
                    self.at += 2;
                }
                (Some(&byte), _) if byte == quote => {
                    self.at += 1;
                    return String::from_utf8(value).map_err(|_| UNREADABLE);
                }
                (Some(b'\\'), Some(&next)) if next == quote || next == b'\\' => {
                    value.push(next);
                    self.at += 2;
                }
                (Some(b'\\'), _) | (None, _) => return Err(UNREADABLE),
                (Some(&byte), _) if byte < 0x20 => return Err(UNREADABLE),
                (Some(&byte), _) => {
                    value.push(byte);
                    self.at += 1;
                }
            }
        }
    }

    fn next(&mut self) -> Result<Option<Token<'text>>, &'static str> {
        self.skip_blanks()?;
        let Some(&first) = self.rest().first() else { return Ok(None) };
        match first {
            b'`' | b'"' => self.quoted(first).map(|name| Some(Token::Name(name))),
            b'\'' => self.quoted(first).map(|text| Some(Token::Text(text))),
            _ if is_word_byte(first) => {
                let start = self.at;
                let length = self.rest().iter().position(|&byte| !is_word_byte(byte)).unwrap_or(self.rest().len());
                self.at += length;
                Ok(Some(Token::Word(&self.text[start..start + length])))
            }
            b'(' | b')' | b',' | b'.' | b'=' => {
                self.at += 1;
                Ok(Some(Token::Mark(first)))
            }
            _ => Err(UNREADABLE),
        }
    }
}

struct Parser<'text> {
    lexer: Lexer<'text>,
    token: Option<Token<'text>>,
}

fn is_bare_name(word: &str) -> bool {
    word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') && word.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

impl<'text> Parser<'text> {
    fn advance(&mut self) -> Result<(), &'static str> {
        self.token = self.lexer.next()?;
        Ok(())
    }

    fn is_at_word(&self, word: &str) -> bool {
        matches!(&self.token, Some(Token::Word(found)) if found.eq_ignore_ascii_case(word))
    }

    fn take_word(&mut self, word: &str) -> Result<bool, &'static str> {
        let found = self.is_at_word(word);
        if found {
            self.advance()?;
        }
        Ok(found)
    }

    fn take_mark(&mut self, mark: u8) -> Result<bool, &'static str> {
        let found = self.token == Some(Token::Mark(mark));
        if found {
            self.advance()?;
        }
        Ok(found)
    }

    fn name(&mut self) -> Result<String, &'static str> {
        let name = match &self.token {
            Some(Token::Name(name)) if !name.is_empty() => name.clone(),
            Some(Token::Word(word)) if is_bare_name(word) => word.to_string(),
            _ => return Err(NOT_ROWS),
        };
        self.advance()?;
        Ok(name)
    }

    fn columns(&mut self) -> Result<Vec<String>, &'static str> {
        let mut columns = Vec::new();
        if !self.take_mark(b'(')? {
            return Ok(columns);
        }
        loop {
            let mut column = self.name()?;
            while self.take_mark(b'.')? {
                column.push('.');
                column.push_str(&self.name()?);
            }
            columns.push(column);
            if self.take_mark(b')')? {
                return Ok(columns);
            }
            if !self.take_mark(b',')? {
                return Err(NOT_ROWS);
            }
        }
    }

    fn setting_value(&mut self) -> Result<String, &'static str> {
        let mut value = match &self.token {
            Some(Token::Word(word)) => word.to_string(),
            Some(Token::Text(text)) => text.clone(),
            _ => return Err(UNREADABLE),
        };
        let is_number = matches!(self.token, Some(Token::Word(_)));
        self.advance()?;
        if is_number && self.take_mark(b'.')? {
            let Some(Token::Word(fraction)) = self.token else { return Err(UNREADABLE) };
            value = format!("{value}.{fraction}");
            self.advance()?;
        }
        Ok(value)
    }

    fn settings(&mut self) -> Result<Vec<(String, String)>, &'static str> {
        let mut settings = Vec::new();
        if !self.take_word("SETTINGS")? {
            return Ok(settings);
        }
        loop {
            let name = self.name()?;
            if !self.take_mark(b'=')? {
                return Err(UNREADABLE);
            }
            settings.push((name, self.setting_value()?));
            if !self.take_mark(b',')? {
                return Ok(settings);
            }
        }
    }
}

pub fn split(text: &str) -> Result<(Statement, &str), &'static str> {
    let mut parser = Parser { lexer: Lexer { text, at: 0 }, token: None };
    parser.advance()?;
    if !parser.take_word("INSERT")? {
        return Err(NOT_AN_INSERT);
    }
    if !parser.take_word("INTO")? {
        return Err(NOT_ROWS);
    }
    parser.take_word("TABLE")?;
    if parser.is_at_word("FUNCTION") {
        return Err(NOT_ROWS);
    }
    let mut table = parser.name()?;
    let mut database = None;
    if parser.take_mark(b'.')? {
        database = Some(table);
        table = parser.name()?;
    }
    let columns = parser.columns()?;
    let settings = parser.settings()?;
    if !parser.is_at_word("FORMAT") {
        return Err(NOT_ROWS);
    }
    let format = parser.lexer.next()?;
    match format {
        Some(Token::Word(format)) if FORMATS.contains(&format) => Ok((Statement { database, table, columns, settings }, &text[parser.lexer.at..])),
        _ => Err(NOT_THIS_FORMAT),
    }
}

pub fn quoted_name(name: &str) -> String {
    format!("`{}`", name.replace('\\', "\\\\").replace('`', "\\`"))
}

impl Statement {
    pub fn quoted_table(&self) -> String {
        let table = quoted_name(&self.table);
        match &self.database {
            Some(database) => format!("{}.{table}", quoted_name(database)),
            None => table,
        }
    }

    pub fn canonical(&self) -> String {
        let columns = if self.columns.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.columns.iter().map(|column| quoted_name(column)).collect::<Vec<String>>().join(", "))
        };
        format!("INSERT INTO {}{columns} FORMAT JSONEachRow", self.quoted_table())
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.database.iter().chain([&self.table]).chain(&self.columns).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical(text: &str) -> String {
        split(text).unwrap().0.canonical()
    }

    #[test]
    fn reads_an_insert_and_leaves_its_rows() {
        let (statement, rows) = split("insert into clinic.visits (id, `odd ``name`, nested.key) settings async_insert = 1, a='x', b=1.5 format JSONEachRow {\"id\":1}").unwrap();
        assert_eq!(statement.canonical(), "INSERT INTO `clinic`.`visits` (`id`, `odd \\`name`, `nested.key`) FORMAT JSONEachRow");
        assert_eq!(statement.settings, [("async_insert", "1"), ("a", "x"), ("b", "1.5")].map(|(name, value)| (name.to_string(), value.to_string())).to_vec());
        assert_eq!(rows, " {\"id\":1}");
        for format in FORMATS {
            assert_eq!(canonical(&format!("INSERT INTO TABLE visits FORMAT {format}\n")), "INSERT INTO `visits` FORMAT JSONEachRow");
        }
    }

    #[test]
    fn comments_and_quotes_do_not_hide_what_the_statement_is() {
        assert_eq!(canonical("/* a /* nested */ SELECT */ INSERT -- x\n INTO # y\n t // z\n FORMAT #!w\n NDJSON"), "INSERT INTO `t` FORMAT JSONEachRow");
        assert_eq!(canonical("INSERT INTO `t FORMAT Values` FORMAT JSONEachRow"), "INSERT INTO `t FORMAT Values` FORMAT JSONEachRow");
        assert_eq!(canonical("INSERT INTO \"a\\\"b\".\"c\" FORMAT JSONEachRow"), "INSERT INTO `a\"b`.`c` FORMAT JSONEachRow");
        for refused in [
            "INSERT INTO t FORMAT Values --FORMAT JSONEachRow\n(1)",
            "INSERT INTO t FORMAT/**/Native",
            "INSERT INTO t /* FORMAT JSONEachRow",
            "INSERT INTO t FORMAT 'JSONEachRow'",
            "INSERT INTO t FORMAT `JSONEachRow`",
            "INSERT INTO `t\\x41` FORMAT JSONEachRow",
        ] {
            assert!(split(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn refuses_every_statement_whose_rows_it_cannot_read() {
        for refused in [
            "",
            "SELECT 1",
            "SELECT 1; INSERT INTO t FORMAT JSONEachRow",
            "INSERT t FORMAT JSONEachRow",
            "INSERT INTO t",
            "INSERT INTO t VALUES (1)",
            "INSERT INTO t (a) VALUES (1)",
            "INSERT INTO t SELECT * FROM input('a String') FORMAT JSONEachRow",
            "INSERT INTO t WITH x AS (SELECT 1) SELECT * FROM x",
            "INSERT INTO t FROM INFILE 'rows.json' FORMAT JSONEachRow",
            "INSERT INTO t RETURNING (SELECT a) FORMAT JSONEachRow",
            "INSERT INTO t (* EXCEPT(a)) FORMAT JSONEachRow",
            "INSERT INTO FUNCTION url('http://127.0.0.1', JSONEachRow) FORMAT JSONEachRow",
            "INSERT INTO TABLE FUNCTION remote('127.0.0.1', d, t) FORMAT JSONEachRow",
            "INSERT INTO {name:Identifier} FORMAT JSONEachRow",
            "INSERT INTO t FORMAT jsoneachrow",
            "INSERT INTO t FORMAT JSONCompactEachRow",
            "INSERT INTO t FORMAT RowBinary",
            "INSERT INTO t FORMAT Parquet",
            "INSERT INTO t FORMAT",
            "INSERT INTO t SETTINGS a FORMAT JSONEachRow",
            "INSERT INTO a.b.c FORMAT JSONEachRow",
            "ALTER TABLE t DELETE WHERE 1",
        ] {
            assert!(split(refused).is_err(), "{refused}");
        }
    }
}

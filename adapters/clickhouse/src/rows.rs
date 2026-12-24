use json::Value;

#[derive(Debug, PartialEq)]
pub struct BadRow {
    number: usize,
    reason: &'static str,
    at: usize,
}

const NOT_AN_OBJECT: &str = "not a JSON object";

impl BadRow {
    pub fn reason(&self) -> String {
        format!("row {} can't be read: {} at byte {} of the row", self.number, self.reason, self.at)
    }
}

fn object_length(text: &str) -> usize {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut is_escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        if in_string {
            match byte {
                _ if is_escaped => is_escaped = false,
                b'\\' => is_escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

fn parse_object(text: &str, number: usize) -> Result<Value, BadRow> {
    match json::parse(text) {
        Ok(row @ Value::Object(_)) => Ok(row),
        Ok(_) => Err(BadRow { number, reason: NOT_AN_OBJECT, at: 0 }),
        Err(error) => Err(BadRow { number, reason: error.reason, at: error.at }),
    }
}

fn is_blank(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r')
}

pub fn parse(text: &str) -> Result<Vec<Value>, BadRow> {
    let mut rest = text.trim_matches(is_blank);
    rest = rest.strip_suffix(';').unwrap_or(rest).trim_end_matches(is_blank);
    if let Some(inside) = rest.strip_prefix('[') {
        rest = inside.strip_suffix(']').ok_or(BadRow { number: 1, reason: "an array of rows without its end", at: 0 })?.trim_matches(is_blank);
    }
    let mut rows = Vec::new();
    while !rest.is_empty() {
        let number = rows.len() + 1;
        if !rest.starts_with('{') {
            return Err(BadRow { number, reason: NOT_AN_OBJECT, at: 0 });
        }
        let (row, after) = rest.split_at(object_length(rest));
        rows.push(parse_object(row, number)?);
        let after = after.trim_start_matches(is_blank);
        rest = after.strip_prefix(',').unwrap_or(after).trim_start_matches(is_blank);
    }
    Ok(rows)
}

pub fn written(rows: &[Value]) -> String {
    let mut body = String::new();
    for row in rows {
        json::write(&mut body, row);
        body.push('\n');
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rows_however_they_are_separated() {
        for text in [
            "{\"a\":\"}\\\"{\"}\n{\"a\":[{}]}\n",
            "{\"a\":\"}\\\"{\"}{\"a\":[{}]}",
            "{\"a\":\"}\\\"{\"} , {\"a\":[{}]};",
            "[{\"a\":\"}\\\"{\"},\n {\"a\":\n[{}]}\n]",
        ] {
            assert_eq!(written(&parse(text).unwrap()), "{\"a\":\"}\\\"{\"}\n{\"a\":[{}]}\n", "{text}");
        }
        assert_eq!(parse(" \n"), Ok(Vec::new()));
        assert_eq!(parse("[]"), Ok(Vec::new()));
    }

    #[test]
    fn refuses_anything_that_is_not_an_object_and_says_which_row() {
        assert_eq!(parse("{}\n[1]").err().map(|bad| bad.number), Some(2));
        assert_eq!(parse("{}; SELECT 1").err().map(|bad| bad.number), Some(2));
        for refused in ["(1)", "{\"a\":1", "{\"a\":nan}", "{}{", "[{}", "{} x", "[[{}]]", "1"] {
            assert!(parse(refused).is_err(), "{refused}");
        }
    }
}

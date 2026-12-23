pub fn to_json(literal: &str) -> Result<String, String> {
    let mut output = String::with_capacity(literal.len());
    let mut characters = literal.chars();
    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' => json::write_string(&mut output, &string_until(character, &mut characters)?),
            _ => output.push(character),
        }
    }
    Ok(output)
}

fn string_until(quote: char, characters: &mut std::str::Chars) -> Result<String, String> {
    let mut content = String::new();
    while let Some(character) = characters.next() {
        if character == quote {
            return Ok(content);
        }
        content.push(if character == '\\' { escaped(characters)? } else { character });
    }
    Err("a string without its closing quote".to_string())
}

fn escaped(characters: &mut std::str::Chars) -> Result<char, String> {
    let kind = characters.next().ok_or("an escape at the end")?;
    match kind {
        'n' => Ok('\n'),
        't' => Ok('\t'),
        'r' => Ok('\r'),
        '\\' | '\'' | '"' => Ok(kind),
        'x' => code_point(characters, 2),
        'u' => code_point(characters, 4),
        'U' => code_point(characters, 8),
        _ => Err(format!("unknown escape \\{kind}")),
    }
}

fn code_point(characters: &mut std::str::Chars, digit_count: usize) -> Result<char, String> {
    let digits: String = characters.take(digit_count).collect();
    u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32).ok_or_else(|| format!("bad code point {digits}"))
}

#[cfg(test)]
mod tests {
    use super::to_json;

    #[test]
    fn rewrites_both_quotes_and_escapes() {
        assert_eq!(to_json(r#"[{'text': 'O\'Neil', 'start': 3}]"#).unwrap(), r#"[{"text": "O'Neil", "start": 3}]"#);
        assert_eq!(to_json(r#"["it's", 'say "hi"', 'a\nb\xe9']"#).unwrap(), "[\"it's\", \"say \\\"hi\\\"\", \"a\\nb\u{e9}\"]");
        assert!(to_json("['open").is_err());
    }
}

const LONGEST_KEY: usize = 64;
const LONGEST_VALUE: usize = 256;
const SHORTEST_SPACED_IDENTIFIER: usize = 5;
const UNQUOTED_VALUE_STOPS: &[u8] = b",;&)}]\"'<>|\\";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Separator {
    Equals,
    Colon,
    Space,
    SqlColumn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyedValue<'a> {
    pub key: &'a str,
    pub key_start: usize,
    pub start: usize,
    pub end: usize,
    pub region_end: usize,
    pub separator: Separator,
}

pub fn keyed_values(text: &str) -> Vec<KeyedValue<'_>> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut position = 0;
    while position < bytes.len() {
        if !starts_key(bytes, position) {
            position += 1;
            continue;
        }
        let key_end = end_of_key(bytes, position);
        match value_after_key(text, position, key_end) {
            Some(keyed) => {
                position = keyed.end;
                found.push(keyed);
            }
            None => position = key_end.max(position + 1),
        }
    }
    found.extend(sql_insert_values(text));
    found.extend(markup_values(text));
    found
}

fn is_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
}

fn is_quote(byte: u8) -> bool {
    byte == b'"' || byte == b'\''
}

fn starts_key(bytes: &[u8], position: usize) -> bool {
    let first = bytes[position];
    let can_start = first.is_ascii_alphabetic() || first == b'_' || first == b'@';
    can_start && (position == 0 || !(is_key_byte(bytes[position - 1]) || bytes[position - 1] == b'@'))
}

fn end_of_key(bytes: &[u8], start: usize) -> usize {
    let mut end = start + 1;
    while end < bytes.len() && is_key_byte(bytes[end]) {
        end += 1;
    }
    while end > start + 1 && matches!(bytes[end - 1], b'.' | b'-') {
        end -= 1;
    }
    end
}

fn skip(bytes: &[u8], start: usize, is_skipped: fn(&u8) -> bool) -> usize {
    start + bytes.iter().skip(start).take_while(|&byte| is_skipped(byte)).count()
}

fn skip_blanks(bytes: &[u8], start: usize) -> usize {
    skip(bytes, start, |byte| matches!(byte, b' ' | b'\t'))
}

fn skip_whitespace(bytes: &[u8], start: usize) -> usize {
    skip(bytes, start, u8::is_ascii_whitespace)
}

fn value_after_key(text: &str, key_start: usize, key_end: usize) -> Option<KeyedValue<'_>> {
    let bytes = text.as_bytes();
    if key_end - key_start > LONGEST_KEY {
        return None;
    }
    let key_is_quoted = key_start > 0 && is_quote(bytes[key_start - 1]) && bytes.get(key_end) == Some(&bytes[key_start - 1]);
    let after_key = if key_is_quoted { key_end + 1 } else { key_end };
    let mut cursor = skip_blanks(bytes, after_key);
    let separator = match bytes.get(cursor) {
        Some(b'=') if bytes.get(cursor + 1) != Some(&b'=') => Separator::Equals,
        Some(b':') if !matches!(bytes.get(cursor + 1), Some(b':' | b'/' | b'=')) => Separator::Colon,
        Some(_) if cursor > after_key && !key_is_quoted => Separator::Space,
        _ => return None,
    };
    if separator != Separator::Space {
        cursor = skip_blanks(bytes, cursor + 1);
    }
    let (start, end, region_end) = match bytes.get(cursor) {
        Some(&quote) if is_quote(quote) && separator != Separator::Space => quoted_value(bytes, cursor)?,
        Some(_) => {
            let (start, end) = unquoted_value(text, cursor)?;
            (start, end, end)
        }
        None => return None,
    };
    if separator == Separator::Space && !looks_like_an_identifier(&bytes[start..end]) {
        return None;
    }
    Some(KeyedValue { key: &text[key_start..key_end], key_start, start, end, region_end, separator })
}

fn looks_like_an_identifier(value: &[u8]) -> bool {
    value.len() >= SHORTEST_SPACED_IDENTIFIER
        && value.iter().any(u8::is_ascii_digit) && !value.iter().any(|&byte| byte == b'=' || byte == b':')
}

fn quoted_value(bytes: &[u8], opening: usize) -> Option<(usize, usize, usize)> {
    let quote = bytes[opening];
    let start = opening + 1;
    let mut end = start;
    while end < bytes.len() && end - start <= LONGEST_VALUE {
        match bytes[end] {
            b'\\' => end += 2,
            b'\n' => return None,
            byte if byte == quote => return (end > start).then_some((start, end, end + 1)),
            _ => end += 1,
        }
    }
    None
}

fn unquoted_value(text: &str, start: usize) -> Option<(usize, usize)> {
    let first = text[start..].chars().next()?;
    if !first.is_alphanumeric() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut end = start;
    while end < bytes.len() && end - start <= LONGEST_VALUE && !bytes[end].is_ascii_whitespace() && !UNQUOTED_VALUE_STOPS.contains(&bytes[end]) {
        end += 1;
    }
    while end > start && matches!(bytes[end - 1], b'.' | b':') {
        end -= 1;
    }
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (end > start).then_some((start, end))
}

fn markup_values(text: &str) -> Vec<KeyedValue<'_>> {
    let mut found = Vec::new();
    let mut opened: Option<usize> = None;
    let mut opened_tag: Option<(usize, usize)> = None;
    let mut heading: Option<(usize, usize)> = None;
    for (at, mark) in text.match_indices(['<', '>']) {
        if mark == ">" {
            opened_tag = opened.take().map(|opening| (opening, at + 1));
            continue;
        }
        let closed_tag = opened_tag.take().filter(|&(opening, start)| closes(text, opening, start, at));
        if let Some((opening, start)) = closed_tag {
            let tag = (opening + 1, end_of_tag_name(text, opening + 1));
            let tag_name = &text[tag.0..tag.1];
            let heading_of_cell = heading.take().filter(|_| tag_name == "td");
            let (key_start, key_end) = heading_of_cell.unwrap_or(tag);
            found.push(KeyedValue { key: &text[key_start..key_end], key_start, start, end: at, region_end: at, separator: Separator::Equals });
            if tag_name == "th" && text[start..at].bytes().all(|byte| is_key_byte(byte) || byte == b' ') {
                heading = Some((start, at));
            }
        }
        opened = Some(at);
    }
    found
}

fn closes(text: &str, opening: usize, start: usize, closing: usize) -> bool {
    let tag = &text[opening + 1..end_of_tag_name(text, opening + 1)];
    !tag.is_empty() && start < closing && closing - start <= LONGEST_VALUE && text[closing..].strip_prefix("</").is_some_and(|rest| rest.starts_with(tag))
}

fn end_of_tag_name(text: &str, start: usize) -> usize {
    skip(text.as_bytes(), start, |&byte| is_key_byte(byte))
}

fn sql_insert_values(text: &str) -> Vec<KeyedValue<'_>> {
    let mut found = Vec::new();
    if !text.as_bytes().contains(&b'(') {
        return found;
    }
    let lowercased = text.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(offset) = lowercased[search_from..].find("values") {
        let values_at = search_from + offset;
        search_from = values_at + "values".len();
        let Some(columns) = column_list_before(text, values_at) else { continue };
        let mut cursor = skip_whitespace(text.as_bytes(), search_from);
        while text.as_bytes().get(cursor) == Some(&b'(') {
            let Some((row, after_row)) = row_values(text, cursor + 1) else { break };
            if row.len() == columns.len() {
                for (&(key_start, key_end), (start, end, region_end)) in columns.iter().zip(row) {
                    found.push(KeyedValue { key: &text[key_start..key_end], key_start, start, end, region_end, separator: Separator::SqlColumn });
                }
            }
            cursor = skip_whitespace(text.as_bytes(), after_row);
            if text.as_bytes().get(cursor) != Some(&b',') {
                break;
            }
            cursor = skip_whitespace(text.as_bytes(), cursor + 1);
        }
    }
    found
}

fn column_list_before(text: &str, values_at: usize) -> Option<Vec<(usize, usize)>> {
    let bytes = text.as_bytes();
    let before = text[..values_at].trim_end();
    if !before.ends_with(')') {
        return None;
    }
    let close = before.len() - 1;
    let open = before.rfind('(')?;
    let mut columns = Vec::new();
    let mut position = open + 1;
    while position < close {
        position = skip_whitespace(bytes, position);
        let quoted = matches!(bytes[position], b'"' | b'`' | b'[');
        let start = if quoted { position + 1 } else { position };
        let mut end = start;
        while end < close && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            end += 1;
        }
        if end == start {
            return None;
        }
        columns.push((start, end));
        position = if quoted { end + 1 } else { end };
        position = skip_whitespace(bytes, position);
        if position < close && bytes[position] != b',' {
            return None;
        }
        position += 1;
    }
    (!columns.is_empty()).then_some(columns)
}

fn row_values(text: &str, mut position: usize) -> Option<(Vec<(usize, usize, usize)>, usize)> {
    let bytes = text.as_bytes();
    let mut values = Vec::new();
    loop {
        position = skip_whitespace(bytes, position);
        let value = match bytes.get(position)? {
            b'\'' => {
                let start = position + 1;
                let mut end = start;
                while bytes.get(end) != Some(&b'\'') || bytes.get(end + 1) == Some(&b'\'') {
                    end += if bytes.get(end)? == &b'\'' { 2 } else { 1 };
                }
                (start, end, end + 1)
            }
            _ => {
                let start = position;
                let mut end = start;
                while end < bytes.len() && !matches!(bytes[end], b',' | b')') {
                    end += 1;
                }
                let trimmed_end = start + text[start..end].trim_end().len();
                (start, trimmed_end, trimmed_end)
            }
        };
        values.push(value);
        position = skip_whitespace(bytes, value.2);
        match bytes.get(position)? {
            b',' => position += 1,
            b')' => return Some((values, position + 1)),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_table_headings_name_their_values() {
        let named = |text: &'static str| -> Vec<(&str, &str)> { keyed_values(text).into_iter().filter(|keyed| text[..keyed.start].ends_with('>')).map(|keyed| (keyed.key, &text[keyed.start..keyed.end])).collect() };
        assert_eq!(named("<root><city type=\"str\">Lund</city></root>"), [("city", "Lund")]);
        assert_eq!(named("<tr><th>post-code</th><td>10016</td></tr>"), [("th", "post-code"), ("post-code", "10016")]);
        assert_eq!(named("a < b > c </d>"), []);
    }

    fn pairs(text: &str) -> Vec<(&str, &str, Separator)> {
        keyed_values(text).into_iter().map(|keyed| (keyed.key, &text[keyed.start..keyed.end], keyed.separator)).collect()
    }

    #[test]
    fn reads_logfmt_json_and_spaced_labels() {
        assert_eq!(
            pairs(r#"mrn=G47-41535 patient="Haugen, Sven" {"memberId": "MBR1"} MRN 9124-7449 rx: RX-1"#),
            vec![
                ("mrn", "G47-41535", Separator::Equals),
                ("patient", "Haugen, Sven", Separator::Equals),
                ("memberId", "MBR1", Separator::Colon),
                ("MRN", "9124-7449", Separator::Space),
                ("rx", "RX-1", Separator::Colon),
            ]
        );
    }

    #[test]
    fn spaced_values_need_a_digit_and_urls_are_not_keys() {
        assert_eq!(pairs("for patient Yuxuan at https://example.com, booked at 08:43, PUT /fhir/Patient 401"), vec![]);
    }

    #[test]
    fn unquoted_values_stop_at_delimiters() {
        assert_eq!(
            pairs("GET /search?first=Tsion&last=Dlamini {mrn=H05811243, insurance=NEC4}"),
            vec![("first", "Tsion", Separator::Equals), ("last", "Dlamini", Separator::Equals), ("mrn", "H05811243", Separator::Equals), ("insurance", "NEC4", Separator::Equals)]
        );
    }

    #[test]
    fn pairs_sql_insert_columns_with_their_values() {
        let text = "INSERT INTO appointments (patient_name, mrn, starts_at) VALUES ('O''Neil, Ann', 'H08079442', 42)";
        assert_eq!(
            pairs(text).into_iter().filter(|pair| pair.2 == Separator::SqlColumn).collect::<Vec<_>>(),
            vec![("patient_name", "O''Neil, Ann", Separator::SqlColumn), ("mrn", "H08079442", Separator::SqlColumn), ("starts_at", "42", Separator::SqlColumn)]
        );
    }
}

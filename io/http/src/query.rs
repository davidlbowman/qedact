const UPPERCASE_HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

pub fn query_string(pairs: &[(&str, &str)]) -> String {
    let mut query = String::new();
    for (index, (key, value)) in pairs.iter().enumerate() {
        query.push(if index == 0 { '?' } else { '&' });
        query.push_str(&percent_encode(key));
        query.push('=');
        query.push_str(&percent_encode(value));
    }
    query
}

fn percent_encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(UPPERCASE_HEX_DIGITS[(byte / 16) as usize] as char);
            encoded.push(UPPERCASE_HEX_DIGITS[(byte % 16) as usize] as char);
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::query_string;

    #[test]
    fn percent_encodes_every_key_and_value() {
        assert_eq!(query_string(&[]), "");
        assert_eq!(query_string(&[("query", "{a=\"b c\"}"), ("limit", "5")]), "?query=%7Ba%3D%22b%20c%22%7D&limit=5");
    }
}

use hits::Hit;

const SHORTEST_BASE64: usize = 16;
const SHORTEST_HEXADECIMAL: usize = 24;

#[derive(Clone, Debug, PartialEq)]
pub struct Encoded {
    pub start: usize,
    pub end: usize,
    pub decoded: String,
}

fn is_encoding_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'-' | b'_')
}

fn readable_text(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    text.chars().all(|character| !character.is_control() || character.is_whitespace()).then_some(text)
}

fn from_base64(token: &str) -> Option<String> {
    readable_text(base64::decode(&token.replace('-', "+").replace('_', "/"))?)
}

fn decode(token: &str) -> Option<String> {
    let is_hexadecimal = token.len() >= SHORTEST_HEXADECIMAL && token.len() % 2 == 0 && token.bytes().all(|byte| byte.is_ascii_hexdigit());
    let from_hexadecimal = if is_hexadecimal { hex::decode(token).and_then(readable_text) } else { None };
    from_hexadecimal.or_else(|| if token.len() >= SHORTEST_BASE64 { from_base64(token) } else { None })
}

pub fn encoded_texts(text: &str) -> Vec<Encoded> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let length = bytes[start..].iter().take_while(|&&byte| is_encoding_byte(byte)).count();
        let end = start + length;
        if length >= SHORTEST_BASE64 {
            if let Some(decoded) = decode(&text[start..end]) {
                let padding = bytes[end..].iter().take(2).take_while(|&&byte| byte == b'=').count();
                found.push(Encoded { start, end: end + padding, decoded });
            }
        }
        start = end + 1;
    }
    found
}

impl Encoded {
    pub fn covered_by(&self, hits: &[Hit]) -> Option<Hit> {
        let strongest = hits.iter().max_by(|one, other| one.score.total_cmp(&other.score))?;
        Some(Hit { start: self.start, end: self.end, ..strongest.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_its_url_form_and_hexadecimal_inside_a_text() {
        let note = "patient Ada Okafor, SSN 536-22-8814?>";
        let standard = base64::encode(note.as_bytes());
        for token in [standard.clone(), standard.trim_end_matches('=').replace('+', "-").replace('/', "_"), hex::encode(note.as_bytes())] {
            let text = format!("body={token}; done");
            let found = encoded_texts(&text);
            assert_eq!(found.len(), 1, "{text}");
            assert_eq!((&text[found[0].start..found[0].end], found[0].decoded.as_str()), (token.as_str(), note));
        }
    }

    #[test]
    fn leaves_identifiers_words_and_binary_alone() {
        for text in ["4bf92f3577b34da6a3ce929d0e0e4736", "interoperabilities and responsibilities", "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB", "/usr/local/share/ca-certificates/extra", "com/example/billing/InvoiceService"] {
            assert!(encoded_texts(text).is_empty(), "{text} {:?}", encoded_texts(text));
        }
    }
}

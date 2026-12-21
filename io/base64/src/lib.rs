const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PADDING: u8 = b'=';

pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte_at = |index: usize| *chunk.get(index).unwrap_or(&0) as u32;
        let group = byte_at(0) << 16 | byte_at(1) << 8 | byte_at(2);
        let symbol = |shift: u32| ALPHABET[(group >> shift) as usize & 63] as char;
        text.push(symbol(18));
        text.push(symbol(12));
        text.push(if chunk.len() > 1 { symbol(6) } else { PADDING as char });
        text.push(if chunk.len() > 2 { symbol(0) } else { PADDING as char });
    }
    text
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    let unpadded = text.trim_end_matches(PADDING as char).as_bytes();
    let padding = text.len() - unpadded.len();
    let padded_wrongly = padding > 2 || (padding > 0 && text.len() % 4 != 0);
    if padded_wrongly || unpadded.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(unpadded.len() * 3 / 4);
    let mut pending_bits: u32 = 0;
    let mut pending_count = 0;
    for &symbol in unpadded {
        pending_bits = (pending_bits << 6) | sextet(symbol)? as u32;
        pending_count += 6;
        if pending_count >= 8 {
            pending_count -= 8;
            bytes.push((pending_bits >> pending_count) as u8);
            pending_bits &= (1 << pending_count) - 1;
        }
    }
    Some(bytes)
}

fn sextet(symbol: u8) -> Option<u8> {
    match symbol {
        b'A'..=b'Z' => Some(symbol - b'A'),
        b'a'..=b'z' => Some(symbol - b'a' + 26),
        b'0'..=b'9' => Some(symbol - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn matches_rfc_4648_test_vectors() {
        let vectors = [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")];
        for (plain, encoded) in vectors {
            assert_eq!(encode(plain.as_bytes()), encoded);
            assert_eq!(decode(encoded), Some(plain.as_bytes().to_vec()));
        }
    }

    #[test]
    fn reads_the_url_safe_alphabet_and_missing_padding() {
        assert_eq!(decode("-_8"), Some(vec![0xfb, 0xff]));
        assert_eq!(decode("Zg"), Some(b"f".to_vec()));
    }

    #[test]
    fn refuses_bad_padding_lengths_and_symbols() {
        assert_eq!(decode("Zg="), None);
        assert_eq!(decode("Z===="), None);
        assert_eq!(decode("Zm9vY"), None);
        assert_eq!(decode("Zm9v!A=="), None);
    }
}

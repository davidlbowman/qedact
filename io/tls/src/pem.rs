use crate::error::Error;

const BASE64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const BEGIN_PREFIX: &str = "-----BEGIN ";
const END_PREFIX: &str = "-----END ";
const BOUNDARY_SUFFIX: &str = "-----";

fn base64_value(character: u8) -> Option<u32> {
    BASE64_ALPHABET.iter().position(|&symbol| symbol == character).map(|position| position as u32)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(text.len() * 3 / 4);
    let mut pending_bits: u32 = 0;
    let mut pending_count = 0;
    let mut padding = 0;
    for &character in text.as_bytes() {
        if matches!(character, b' ' | b'\n' | b'\r' | b'\t') {
            continue;
        }
        if character == b'=' {
            padding += 1;
            continue;
        }
        if padding > 0 {
            return None;
        }
        pending_bits = (pending_bits << 6) | base64_value(character)?;
        pending_count += 6;
        if pending_count >= 8 {
            pending_count -= 8;
            decoded.push((pending_bits >> pending_count) as u8);
            pending_bits &= (1 << pending_count) - 1;
        }
    }
    if padding > 2 || pending_bits != 0 {
        return None;
    }
    Some(decoded)
}

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut encoded = String::new();
    for chunk in bytes.chunks(3) {
        let group = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        let symbol = |shift: u32| BASE64_ALPHABET[(group >> shift) as usize & 63] as char;
        encoded.push(symbol(18));
        encoded.push(symbol(12));
        encoded.push(if chunk.len() > 1 { symbol(6) } else { '=' });
        encoded.push(if chunk.len() > 2 { symbol(0) } else { '=' });
    }
    encoded
}

pub fn blocks(text: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut blocks = Vec::new();
    let mut open_block: Option<(String, String)> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(BEGIN_PREFIX) {
            let Some(label) = rest.strip_suffix(BOUNDARY_SUFFIX) else {
                return Err(Error::config("bad PEM BEGIN line"));
            };
            open_block = Some((label.to_string(), String::new()));
        } else if let Some(rest) = line.strip_prefix(END_PREFIX) {
            let Some((label, base64)) = open_block.take() else {
                return Err(Error::config("PEM END without BEGIN"));
            };
            if rest.strip_suffix(BOUNDARY_SUFFIX) != Some(label.as_str()) {
                return Err(Error::Config(format!("PEM END doesn't match BEGIN {label}")));
            }
            let Some(contents) = base64_decode(&base64) else {
                return Err(Error::Config(format!("bad base64 in PEM {label}")));
            };
            blocks.push((label, contents));
        } else if let Some((_, base64)) = open_block.as_mut() {
            let is_rfc1421_header = line.contains(':');
            if !is_rfc1421_header {
                base64.push_str(line);
            }
        }
    }
    Ok(blocks)
}

pub fn certificates(text: &str) -> Result<Vec<Vec<u8>>, Error> {
    Ok(blocks(text)?.into_iter().filter(|(label, _)| label == "CERTIFICATE").map(|(_, contents)| contents).collect())
}

pub fn read_file(path: &str) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|error| Error::Config(format!("{path}: {error}")))
}

//! PEM (RFC 7468): base64 blocks between BEGIN and END lines.

use crate::error::Error;

fn sextet(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Standard base64, ignoring whitespace, with `=` padding.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut padding = 0;
    for &c in text.as_bytes() {
        if c == b' ' || c == b'\n' || c == b'\r' || c == b'\t' {
            continue;
        }
        if c == b'=' {
            padding += 1;
            continue;
        }
        if padding > 0 {
            return None;
        }
        acc = (acc << 6) | sextet(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if padding > 2 || acc != 0 {
        return None;
    }
    Some(out)
}

pub fn base64_encode(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        s.push(A[(n >> 18) as usize & 63] as char);
        s.push(A[(n >> 12) as usize & 63] as char);
        s.push(if chunk.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if chunk.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    s
}

/// Every block in `text`, as (label, contents). Text outside blocks is skipped.
pub fn parse(text: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut out = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("-----BEGIN ") {
            let Some(label) = rest.strip_suffix("-----") else {
                return Err(Error::Config("bad PEM BEGIN line".to_string()));
            };
            current = Some((label.to_string(), String::new()));
        } else if let Some(rest) = line.strip_prefix("-----END ") {
            let Some((label, body)) = current.take() else {
                return Err(Error::Config("PEM END without BEGIN".to_string()));
            };
            if rest.strip_suffix("-----") != Some(label.as_str()) {
                return Err(Error::Config(format!("PEM END doesn't match BEGIN {label}")));
            }
            let Some(der) = base64_decode(&body) else {
                return Err(Error::Config(format!("bad base64 in PEM {label}")));
            };
            out.push((label, der));
        } else if let Some((_, body)) = current.as_mut() {
            // Skip RFC 1421 headers, which have a colon.
            if !line.contains(':') {
                body.push_str(line);
            }
        }
    }
    Ok(out)
}

/// The DER of each CERTIFICATE block.
pub fn certificates(text: &str) -> Result<Vec<Vec<u8>>, Error> {
    Ok(parse(text)?.into_iter().filter(|(l, _)| l == "CERTIFICATE").map(|(_, d)| d).collect())
}

pub fn read_file(path: &str) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|e| Error::Config(format!("{path}: {e}")))
}

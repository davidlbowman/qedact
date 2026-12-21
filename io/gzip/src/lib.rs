//! gzip streams, as in RFC 1952: a header, raw deflate data, and a CRC-32 and length.
//!
//! Deflate itself is Rattle's verified codec, whose decoder is proved to give what a reference
//! decoder that follows RFC 1951 gives. This crate reads and writes the members around it.

use codec::{deflate, inflate};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    /// Not a gzip stream, or a damaged one.
    Invalid,
    /// It holds more than the limit.
    TooLarge,
}

const FTEXT: u8 = 1;
const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;

/// The data of every member of `stream`, one after another, if it is no longer than `limit`.
pub fn decompress(stream: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    let mut rest = stream;
    loop {
        let used = member(rest, limit, &mut data)?;
        rest = &rest[used..];
        if rest.is_empty() {
            return Ok(data);
        }
    }
}

/// Whether `bytes` start as a gzip stream does.
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b
}

/// Appends one member's data to `data`, and gives how many bytes of `stream` it took.
fn member(stream: &[u8], limit: usize, data: &mut Vec<u8>) -> Result<usize, Error> {
    let body = header(stream)?;
    let compressed = &stream[body..];
    let room = limit - data.len().min(limit);
    // The trailer's length is only a hint, mod 2^32 and chosen by the sender, so start from it and grow.
    let mut size = if compressed.len() >= 4 {
        let n = compressed.len();
        u32::from_le_bytes([compressed[n - 4], compressed[n - 3], compressed[n - 2], compressed[n - 1]]) as usize
    } else {
        0
    };
    size = size.max(1024).min(room);
    loop {
        let mut out = vec![0u8; size];
        match inflate(compressed, &mut out) {
            Ok((written, used)) => {
                let tail = &compressed[used..];
                if tail.len() < 8 {
                    return Err(Error::Invalid);
                }
                let crc = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
                let length = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
                let produced = &out[..written];
                if crc != crc32(produced) || length != (written as u64 % (1u64 << 32)) as u32 {
                    return Err(Error::Invalid);
                }
                data.extend_from_slice(produced);
                return Ok(body + used + 8);
            }
            Err(codec::Error::TooSmall) => {
                if size >= room {
                    return Err(Error::TooLarge);
                }
                size = size.saturating_mul(4).min(room);
            }
            Err(codec::Error::Invalid) => return Err(Error::Invalid),
        }
    }
}

/// Where the deflate data of the member that `stream` starts with begins.
fn header(stream: &[u8]) -> Result<usize, Error> {
    if stream.len() < 10 || !is_gzip(stream) || stream[2] != 8 {
        return Err(Error::Invalid);
    }
    let flags = stream[3];
    if flags & 0xe0 != 0 {
        return Err(Error::Invalid);
    }
    let mut at = 10;
    if flags & FEXTRA != 0 {
        if stream.len() - at < 2 {
            return Err(Error::Invalid);
        }
        let extra = stream[at] as usize + 256 * stream[at + 1] as usize;
        at += 2;
        if stream.len() - at < extra {
            return Err(Error::Invalid);
        }
        at += extra;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            loop {
                if at >= stream.len() {
                    return Err(Error::Invalid);
                }
                at += 1;
                if stream[at - 1] == 0 {
                    break;
                }
            }
        }
    }
    if flags & FHCRC != 0 {
        if stream.len() - at < 2 {
            return Err(Error::Invalid);
        }
        let expected = (crc32(&stream[..at]) & 0xffff) as u16;
        if stream[at] as u16 + 256 * stream[at + 1] as u16 != expected {
            return Err(Error::Invalid);
        }
        at += 2;
    }
    let _ = FTEXT;
    Ok(at)
}

/// One gzip member that holds `data`. Level 0 only stores; higher levels, up to 10, take longer
/// and usually give fewer bytes.
pub fn compress(data: &[u8], level: u8) -> Vec<u8> {
    let n = data.len();
    let bound = n + 5 * (n / 65535 + 1);
    let mut out = vec![0u8; 10 + bound + 8];
    out[0] = 0x1f;
    out[1] = 0x8b;
    out[2] = 8;
    out[9] = 255;
    let used = {
        let (_, body) = out.split_at_mut(10);
        let (body, _) = body.split_at_mut(bound);
        deflate(data, level, body)
    };
    let mut end = 10 + used;
    let crc = crc32(data).to_le_bytes();
    let length = ((n as u64) % (1u64 << 32)) as u32;
    for b in crc.iter().chain(length.to_le_bytes().iter()) {
        out[end] = *b;
        end += 1;
    }
    out.truncate(end);
    out
}

/// CRC-32 of ISO 3309, as gzip and PNG use it.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256 {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { 0xedb88320 ^ (c >> 1) } else { c >> 1 };
        }
        table[i] = c;
    }
    let mut crc = 0xffffffffu32;
    for &b in bytes {
        crc = table[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffffffff
}

#[cfg(test)]
mod tests {
    use super::*;

    // `printf 'hello, gzip\n' | gzip -n`
    const HELLO: [u8; 32] = [
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xd7,
        0x51, 0x48, 0xaf, 0xca, 0x2c, 0xe0, 0x02, 0x00, 0x86, 0x1f, 0x82, 0xa4, 0x0c, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn reads_gzip() {
        assert_eq!(decompress(&HELLO, 1000).unwrap(), b"hello, gzip\n".to_vec());
    }

    #[test]
    fn checks_crc() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
        let mut bad = HELLO;
        bad[24] ^= 1;
        assert_eq!(decompress(&bad, 1000), Err(Error::Invalid));
    }

    #[test]
    fn keeps_to_the_limit() {
        let data = vec![b'a'; 100_000];
        let packed = compress(&data, 6);
        assert!(packed.len() < 1000);
        assert_eq!(decompress(&packed, 99_999), Err(Error::TooLarge));
        assert_eq!(decompress(&packed, 100_000).unwrap(), data);
    }

    #[test]
    fn round_trips() {
        let mut data = Vec::new();
        for i in 0..50_000u32 {
            data.push((i * 7919 % 251) as u8);
        }
        for level in [0u8, 1, 6, 9] {
            assert_eq!(decompress(&compress(&data, level), usize::MAX).unwrap(), data);
        }
        assert_eq!(decompress(&compress(b"", 6), 10).unwrap(), Vec::<u8>::new());
        let two = [compress(b"ab", 6), compress(b"cd", 1)].concat();
        assert_eq!(decompress(&two, 10).unwrap(), b"abcd".to_vec());
    }

    #[test]
    fn refuses_junk() {
        assert_eq!(decompress(b"", 10), Err(Error::Invalid));
        assert_eq!(decompress(b"\x1f\x8b\x08\x00garbage!!", 10), Err(Error::Invalid));
        assert_eq!(decompress(&HELLO[..20], 1000), Err(Error::Invalid));
    }
}

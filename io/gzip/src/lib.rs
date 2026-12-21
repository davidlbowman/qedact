use codec::{deflate, inflate};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Invalid,
    TooLarge,
}

const MAGIC: [u8; 2] = [0x1f, 0x8b];
const METHOD_DEFLATE: u8 = 8;
const OPERATING_SYSTEM_UNKNOWN: u8 = 255;
const HEADER_LENGTH: usize = 10;
const TRAILER_LENGTH: usize = 8;
const MINIMUM_OUTPUT_GUESS: usize = 1024;

const FLAG_HEADER_CRC: u8 = 2;
const FLAG_EXTRA: u8 = 4;
const FLAG_NAME: u8 = 8;
const FLAG_COMMENT: u8 = 16;
const RESERVED_FLAGS: u8 = 0xe0;

const CRC32_POLYNOMIAL: u32 = 0xedb88320;
static CRC32_TABLE: [u32; 256] = crc32_table();

pub fn decompress(stream: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    let mut rest = stream;
    loop {
        let consumed = decompress_member(rest, limit, &mut data)?;
        rest = &rest[consumed..];
        if rest.is_empty() {
            return Ok(data);
        }
    }
}

fn has_gzip_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC)
}

fn decompress_member(stream: &[u8], limit: usize, data: &mut Vec<u8>) -> Result<usize, Error> {
    let deflate_start = parse_header(stream)?;
    let compressed = &stream[deflate_start..];
    let remaining_limit = limit - data.len().min(limit);
    let mut output_size = claimed_length(compressed).max(MINIMUM_OUTPUT_GUESS).min(remaining_limit);
    loop {
        let mut output = vec![0u8; output_size];
        match inflate(compressed, &mut output) {
            Ok((written, consumed)) => {
                let trailer = &compressed[consumed..];
                if trailer.len() < TRAILER_LENGTH {
                    return Err(Error::Invalid);
                }
                let crc = read_u32_le(&trailer[0..4]);
                let length = read_u32_le(&trailer[4..8]);
                let produced = &output[..written];
                if crc != crc32(produced) || length != length_mod_2_32(written) {
                    return Err(Error::Invalid);
                }
                data.extend_from_slice(produced);
                return Ok(deflate_start + consumed + TRAILER_LENGTH);
            }
            Err(codec::Error::TooSmall) => {
                if output_size >= remaining_limit {
                    return Err(Error::TooLarge);
                }
                output_size = output_size.saturating_mul(4).min(remaining_limit);
            }
            Err(codec::Error::Invalid) => return Err(Error::Invalid),
        }
    }
}

fn claimed_length(compressed: &[u8]) -> usize {
    match compressed.len().checked_sub(4) {
        Some(start) => read_u32_le(&compressed[start..]) as usize,
        None => 0,
    }
}

fn read_u32_le(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn read_u16_le(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn length_mod_2_32(length: usize) -> u32 {
    (length as u64 % (1u64 << 32)) as u32
}

fn parse_header(stream: &[u8]) -> Result<usize, Error> {
    if stream.len() < HEADER_LENGTH || !has_gzip_magic(stream) || stream[2] != METHOD_DEFLATE {
        return Err(Error::Invalid);
    }
    let flags = stream[3];
    if flags & RESERVED_FLAGS != 0 {
        return Err(Error::Invalid);
    }
    let mut at = HEADER_LENGTH;
    if flags & FLAG_EXTRA != 0 {
        if stream.len() - at < 2 {
            return Err(Error::Invalid);
        }
        let extra_length = read_u16_le(&stream[at..]) as usize;
        at += 2;
        if stream.len() - at < extra_length {
            return Err(Error::Invalid);
        }
        at += extra_length;
    }
    for flag in [FLAG_NAME, FLAG_COMMENT] {
        if flags & flag != 0 {
            let Some(terminator) = stream[at..].iter().position(|&byte| byte == 0) else {
                return Err(Error::Invalid);
            };
            at += terminator + 1;
        }
    }
    if flags & FLAG_HEADER_CRC != 0 {
        if stream.len() - at < 2 {
            return Err(Error::Invalid);
        }
        let expected = (crc32(&stream[..at]) & 0xffff) as u16;
        if read_u16_le(&stream[at..]) != expected {
            return Err(Error::Invalid);
        }
        at += 2;
    }
    Ok(at)
}

pub fn compress(data: &[u8], level: u8) -> Vec<u8> {
    let stored_block_overhead = 5 * (data.len() / 65535 + 1);
    let deflate_bound = data.len() + stored_block_overhead;
    let mut output = vec![0u8; HEADER_LENGTH + deflate_bound + TRAILER_LENGTH];
    output[0] = MAGIC[0];
    output[1] = MAGIC[1];
    output[2] = METHOD_DEFLATE;
    output[9] = OPERATING_SYSTEM_UNKNOWN;
    let deflated = {
        let (_, body) = output.split_at_mut(HEADER_LENGTH);
        let (body, _) = body.split_at_mut(deflate_bound);
        deflate(data, level, body)
    };
    output.truncate(HEADER_LENGTH + deflated);
    output.extend_from_slice(&crc32(data).to_le_bytes());
    output.extend_from_slice(&length_mod_2_32(data.len()).to_le_bytes());
    output
}

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut remainder = i as u32;
        let mut bit = 0;
        while bit < 8 {
            remainder = if remainder & 1 == 1 { CRC32_POLYNOMIAL ^ (remainder >> 1) } else { remainder >> 1 };
            bit += 1;
        }
        table[i] = remainder;
        i += 1;
    }
    table
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffffffffu32;
    for &byte in bytes {
        crc = CRC32_TABLE[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffffffff
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO_FROM_GZIP_CLI: [u8; 32] = [
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xd7,
        0x51, 0x48, 0xaf, 0xca, 0x2c, 0xe0, 0x02, 0x00, 0x86, 0x1f, 0x82, 0xa4, 0x0c, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn reads_what_the_gzip_command_writes() {
        assert_eq!(decompress(&HELLO_FROM_GZIP_CLI, 1000).unwrap(), b"hello, gzip\n".to_vec());
    }

    #[test]
    fn checks_the_crc() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
        let mut corrupted = HELLO_FROM_GZIP_CLI;
        corrupted[24] ^= 1;
        assert_eq!(decompress(&corrupted, 1000), Err(Error::Invalid));
    }

    #[test]
    fn stops_at_the_limit() {
        let data = vec![b'a'; 100_000];
        let packed = compress(&data, 6);
        assert!(packed.len() < 1000);
        assert_eq!(decompress(&packed, 99_999), Err(Error::TooLarge));
        assert_eq!(decompress(&packed, 100_000).unwrap(), data);
    }

    #[test]
    fn round_trips_at_every_level_and_across_members() {
        let mut data = Vec::new();
        for i in 0..50_000u32 {
            data.push((i * 7919 % 251) as u8);
        }
        for level in [0u8, 1, 6, 9] {
            assert_eq!(decompress(&compress(&data, level), usize::MAX).unwrap(), data);
        }
        assert_eq!(decompress(&compress(b"", 6), 10).unwrap(), Vec::<u8>::new());
        let two_members = [compress(b"ab", 6), compress(b"cd", 1)].concat();
        assert_eq!(decompress(&two_members, 10).unwrap(), b"abcd".to_vec());
    }

    #[test]
    fn refuses_junk() {
        assert_eq!(decompress(b"", 10), Err(Error::Invalid));
        assert_eq!(decompress(b"\x1f\x8b\x08\x00garbage!!", 10), Err(Error::Invalid));
        assert_eq!(decompress(&HELLO_FROM_GZIP_CLI[..20], 1000), Err(Error::Invalid));
    }
}

//! HPACK (RFC 7541): header blocks decoded with the static and dynamic tables and Huffman's code,
//! and encoded plainly, with the static table only.

use crate::tables::{CODES, COUNT, FIRST, OFFSET, STATIC, SYMBOLS};

/// What a header block costs against a limit on header lists: each field's name and value, and 32
/// more, as RFC 9113 counts it.
pub fn field_size(name: &str, value: &str) -> usize {
    name.len() + value.len() + 32
}

/// A header block, decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub fields: Vec<(String, String)>,
    /// The list was longer than the limit, so the fields after it were read but not kept.
    pub too_large: bool,
}

/// Why a block can't be decoded. Every one is a connection error, COMPRESSION_ERROR, since the
/// dynamic table can no longer be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);

/// Decodes the header blocks of one direction of a connection, in order.
#[derive(Clone, Debug)]
pub struct Decoder {
    /// Newest first.
    table: Vec<(String, String)>,
    size: usize,
    /// The table's size, as the encoder last set it.
    max: usize,
    /// The most the encoder may set it to: our SETTINGS_HEADER_TABLE_SIZE.
    limit: usize,
}

impl Decoder {
    pub fn new(limit: usize) -> Decoder {
        Decoder { table: Vec::new(), size: 0, max: limit, limit }
    }

    /// The dynamic table's size, in RFC 7541's terms.
    pub fn table_size(&self) -> usize {
        self.size
    }

    /// Decodes `block`, keeping fields while their list is no longer than `max_list`.
    pub fn decode(&mut self, block: &[u8], max_list: usize) -> Result<Block, Error> {
        let mut out = Block { fields: Vec::new(), too_large: false };
        let mut list = 0usize;
        let mut at = 0usize;
        let mut started = false;
        while at < block.len() {
            let b = block[at];
            let (name, value) = if b & 0x80 != 0 {
                let index = integer(block, &mut at, 7)?;
                self.entry(index)?
            } else if b & 0xc0 == 0x40 {
                let (name, value) = self.literal(block, &mut at, 6)?;
                self.insert(&name, &value);
                (name, value)
            } else if b & 0xe0 == 0x20 {
                if started {
                    return Err(Error("table size update after a field"));
                }
                let size = integer(block, &mut at, 5)?;
                if size > self.limit {
                    return Err(Error("table size update over the limit"));
                }
                self.max = size;
                self.evict(0);
                continue;
            } else {
                // Literals without indexing (0000) and never indexed (0001).
                self.literal(block, &mut at, 4)?
            };
            started = true;
            list = list.saturating_add(field_size(&name, &value));
            if list > max_list {
                out.too_large = true;
            }
            if !out.too_large {
                out.fields.push((name, value));
            }
        }
        Ok(out)
    }

    fn entry(&self, index: usize) -> Result<(String, String), Error> {
        if index == 0 {
            return Err(Error("index 0"));
        }
        if index <= STATIC.len() {
            let (n, v) = STATIC[index - 1];
            return Ok((n.to_string(), v.to_string()));
        }
        match self.table.get(index - STATIC.len() - 1) {
            Some((n, v)) => Ok((n.clone(), v.clone())),
            None => Err(Error("index past the table")),
        }
    }

    fn literal(&self, block: &[u8], at: &mut usize, prefix: u8) -> Result<(String, String), Error> {
        let index = integer(block, at, prefix)?;
        let name = if index == 0 {
            string(block, at)?
        } else {
            let (name, _) = self.entry(index)?;
            name
        };
        let value = string(block, at)?;
        Ok((name, value))
    }

    fn insert(&mut self, name: &str, value: &str) {
        let size = field_size(name, value);
        if size > self.max {
            self.table.clear();
            self.size = 0;
            return;
        }
        self.evict(size);
        self.table.insert(0, (name.to_string(), value.to_string()));
        self.size += size;
    }

    /// Drops the oldest entries until `room` more fits.
    fn evict(&mut self, room: usize) {
        while self.size + room > self.max {
            match self.table.pop() {
                Some((n, v)) => self.size -= field_size(&n, &v),
                None => {
                    self.size = 0;
                    return;
                }
            }
        }
    }
}

/// An integer with an `prefix`-bit prefix (RFC 7541 5.1), at most 2^32.
fn integer(block: &[u8], at: &mut usize, prefix: u8) -> Result<usize, Error> {
    let Some(&first) = block.get(*at) else {
        return Err(Error("truncated integer"));
    };
    *at += 1;
    let mask = ((1u16 << prefix) - 1) as u8;
    let mut value = (first & mask) as usize;
    if value < mask as usize {
        return Ok(value);
    }
    let mut shift = 0u32;
    loop {
        let Some(&b) = block.get(*at) else {
            return Err(Error("truncated integer"));
        };
        *at += 1;
        if shift > 28 {
            return Err(Error("integer too large"));
        }
        value += ((b & 0x7f) as usize) << shift;
        if value > 1 << 32 {
            return Err(Error("integer too large"));
        }
        if b & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
}

/// A string literal (RFC 7541 5.2), Huffman-coded or not. Bytes that aren't UTF-8 are replaced.
fn string(block: &[u8], at: &mut usize) -> Result<String, Error> {
    let Some(&first) = block.get(*at) else {
        return Err(Error("truncated string"));
    };
    let huffman = first & 0x80 != 0;
    let len = integer(block, at, 7)?;
    if len > block.len() - *at {
        return Err(Error("truncated string"));
    }
    let raw = &block[*at..*at + len];
    *at += len;
    if huffman {
        let mut out = Vec::with_capacity(len * 8 / 5 + 1);
        huffman_decode(raw, &mut out)?;
        Ok(String::from_utf8_lossy(&out).to_string())
    } else {
        Ok(String::from_utf8_lossy(raw).to_string())
    }
}

/// Decodes Huffman-coded `input` onto `out`. The padding must be fewer than 8 bits, all ones, and
/// EOS may not appear.
pub fn huffman_decode(input: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
    let mut code: u32 = 0;
    let mut len: usize = 0;
    for &byte in input {
        let mut bit = 8;
        while bit > 0 {
            bit -= 1;
            code = (code << 1) | ((byte >> bit) & 1) as u32;
            len += 1;
            if len > 30 {
                return Err(Error("bad Huffman code"));
            }
            let n = COUNT[len] as u32;
            if n > 0 && code >= FIRST[len] && code - FIRST[len] < n {
                let symbol = SYMBOLS[OFFSET[len] as usize + (code - FIRST[len]) as usize];
                if symbol == 256 {
                    return Err(Error("EOS in a Huffman string"));
                }
                out.push(symbol as u8);
                code = 0;
                len = 0;
            }
        }
    }
    if len > 7 || code != (1u32 << len) - 1 {
        return Err(Error("bad Huffman padding"));
    }
    Ok(())
}

/// Huffman-codes `input` onto `out`.
pub fn huffman_encode(input: &[u8], out: &mut Vec<u8>) {
    let mut bits: u64 = 0;
    let mut count: u32 = 0;
    for &b in input {
        let (code, len) = CODES[b as usize];
        bits = (bits << len) | code as u64;
        count += len as u32;
        while count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
        bits &= (1u64 << count) - 1;
    }
    if count > 0 {
        let pad = 8 - count;
        out.push(((bits << pad) | ((1u64 << pad) - 1)) as u8);
    }
}

fn put_integer(out: &mut Vec<u8>, value: usize, prefix: u8, flags: u8) {
    let max = (1usize << prefix) - 1;
    if value < max {
        out.push(flags | value as u8);
        return;
    }
    out.push(flags | max as u8);
    let mut v = value - max;
    while v >= 128 {
        out.push((v % 128 + 128) as u8);
        v /= 128;
    }
    out.push(v as u8);
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    put_integer(out, s.len(), 7, 0);
    out.extend_from_slice(s.as_bytes());
}

/// Encodes `fields` without touching the dynamic table, so the peer's table size doesn't matter:
/// a field the static table has whole is indexed, and the rest are literals without indexing, by
/// the static table's name if it has one. Names are lower-cased.
pub fn encode(fields: &[(String, String)], out: &mut Vec<u8>) {
    for (name, value) in fields {
        let name = name.to_ascii_lowercase();
        let mut whole = 0;
        let mut named = 0;
        for (i, (n, v)) in STATIC.iter().enumerate() {
            if *n == name.as_str() {
                if named == 0 {
                    named = i + 1;
                }
                if *v == value.as_str() {
                    whole = i + 1;
                    break;
                }
            }
        }
        if whole > 0 {
            put_integer(out, whole, 7, 0x80);
        } else if named > 0 {
            put_integer(out, named, 4, 0);
            put_string(out, value);
        } else {
            out.push(0);
            put_string(out, &name);
            put_string(out, value);
        }
    }
}

use crate::tables::{FIRST_HUFFMAN_CODE_OF_LENGTH, FIRST_SYMBOL_INDEX_OF_LENGTH, HUFFMAN_CODES, HUFFMAN_CODES_OF_LENGTH, STATIC_TABLE, SYMBOLS_IN_HUFFMAN_CODE_ORDER};

const FIELD_OVERHEAD: usize = 32;
const LONGEST_HUFFMAN_CODE: usize = 30;
const END_OF_STRING_SYMBOL: u16 = 256;
const LARGEST_INTEGER: usize = 1 << 32;
const LARGEST_INTEGER_SHIFT: u32 = 28;

const INDEXED_FIELD: u8 = 0x80;
const LITERAL_WITH_INDEXING_MASK: u8 = 0xc0;
const LITERAL_WITH_INDEXING: u8 = 0x40;
const TABLE_SIZE_UPDATE_MASK: u8 = 0xe0;
const TABLE_SIZE_UPDATE: u8 = 0x20;
const LITERAL_WITHOUT_INDEXING: u8 = 0x00;
const HUFFMAN_ENCODED: u8 = 0x80;

pub fn field_size(name: &str, value: &str) -> usize {
    name.len() + value.len() + FIELD_OVERHEAD
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderBlock {
    pub fields: Vec<(String, String)>,
    pub over_list_limit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);

#[derive(Clone, Debug)]
pub struct Decoder {
    newest_first: Vec<(String, String)>,
    table_size: usize,
    max_table_size: usize,
    table_size_limit: usize,
}

impl Decoder {
    pub fn new(table_size_limit: usize) -> Decoder {
        Decoder { newest_first: Vec::new(), table_size: 0, max_table_size: table_size_limit, table_size_limit }
    }

    pub fn table_size(&self) -> usize {
        self.table_size
    }

    pub fn decode(&mut self, block: &[u8], max_list: usize) -> Result<HeaderBlock, Error> {
        let mut decoded = HeaderBlock { fields: Vec::new(), over_list_limit: false };
        let mut list_size = 0usize;
        let mut at = 0usize;
        let mut has_field = false;
        while at < block.len() {
            let first = block[at];
            let (name, value) = if first & INDEXED_FIELD != 0 {
                let index = read_integer(block, &mut at, 7)?;
                self.entry(index)?
            } else if first & LITERAL_WITH_INDEXING_MASK == LITERAL_WITH_INDEXING {
                let (name, value) = self.read_literal(block, &mut at, 6)?;
                self.insert(&name, &value);
                (name, value)
            } else if first & TABLE_SIZE_UPDATE_MASK == TABLE_SIZE_UPDATE {
                if has_field {
                    return Err(Error("table size update after a field"));
                }
                let size = read_integer(block, &mut at, 5)?;
                if size > self.table_size_limit {
                    return Err(Error("table size update over the limit"));
                }
                self.max_table_size = size;
                self.evict_until_room_for(0);
                continue;
            } else {
                self.read_literal(block, &mut at, 4)?
            };
            has_field = true;
            list_size = list_size.saturating_add(field_size(&name, &value));
            if list_size > max_list {
                decoded.over_list_limit = true;
            }
            if !decoded.over_list_limit {
                decoded.fields.push((name, value));
            }
        }
        Ok(decoded)
    }

    fn entry(&self, index: usize) -> Result<(String, String), Error> {
        if index == 0 {
            return Err(Error("index 0"));
        }
        if index <= STATIC_TABLE.len() {
            let (name, value) = STATIC_TABLE[index - 1];
            return Ok((name.to_string(), value.to_string()));
        }
        match self.newest_first.get(index - STATIC_TABLE.len() - 1) {
            Some(field) => Ok(field.clone()),
            None => Err(Error("index past the table")),
        }
    }

    fn read_literal(&self, block: &[u8], at: &mut usize, prefix_bits: u8) -> Result<(String, String), Error> {
        let name_index = read_integer(block, at, prefix_bits)?;
        let name = if name_index == 0 { read_string(block, at)? } else { self.entry(name_index)?.0 };
        let value = read_string(block, at)?;
        Ok((name, value))
    }

    fn insert(&mut self, name: &str, value: &str) {
        let size = field_size(name, value);
        if size > self.max_table_size {
            self.newest_first.clear();
            self.table_size = 0;
            return;
        }
        self.evict_until_room_for(size);
        self.newest_first.insert(0, (name.to_string(), value.to_string()));
        self.table_size += size;
    }

    fn evict_until_room_for(&mut self, size: usize) {
        while self.table_size + size > self.max_table_size {
            match self.newest_first.pop() {
                Some((name, value)) => self.table_size -= field_size(&name, &value),
                None => {
                    self.table_size = 0;
                    return;
                }
            }
        }
    }
}

fn read_integer(block: &[u8], at: &mut usize, prefix_bits: u8) -> Result<usize, Error> {
    let Some(&first) = block.get(*at) else {
        return Err(Error("truncated integer"));
    };
    *at += 1;
    let prefix_mask = ((1u16 << prefix_bits) - 1) as u8;
    let mut value = (first & prefix_mask) as usize;
    if value < prefix_mask as usize {
        return Ok(value);
    }
    let mut shift = 0u32;
    loop {
        let Some(&byte) = block.get(*at) else {
            return Err(Error("truncated integer"));
        };
        *at += 1;
        if shift > LARGEST_INTEGER_SHIFT {
            return Err(Error("integer too large"));
        }
        value += ((byte & 0x7f) as usize) << shift;
        if value > LARGEST_INTEGER {
            return Err(Error("integer too large"));
        }
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
}

fn read_string(block: &[u8], at: &mut usize) -> Result<String, Error> {
    let Some(&first) = block.get(*at) else {
        return Err(Error("truncated string"));
    };
    let is_huffman = first & HUFFMAN_ENCODED != 0;
    let length = read_integer(block, at, 7)?;
    if length > block.len() - *at {
        return Err(Error("truncated string"));
    }
    let encoded = &block[*at..*at + length];
    *at += length;
    if is_huffman {
        let mut decoded = Vec::with_capacity(length * 8 / 5 + 1);
        huffman_decode(encoded, &mut decoded)?;
        Ok(String::from_utf8_lossy(&decoded).to_string())
    } else {
        Ok(String::from_utf8_lossy(encoded).to_string())
    }
}

pub fn huffman_decode(input: &[u8], output: &mut Vec<u8>) -> Result<(), Error> {
    let mut code: u32 = 0;
    let mut code_length: usize = 0;
    for &byte in input {
        for bit in (0..8).rev() {
            code = (code << 1) | ((byte >> bit) & 1) as u32;
            code_length += 1;
            if code_length > LONGEST_HUFFMAN_CODE {
                return Err(Error("bad Huffman code"));
            }
            let codes_of_length = HUFFMAN_CODES_OF_LENGTH[code_length] as u32;
            let first_code = FIRST_HUFFMAN_CODE_OF_LENGTH[code_length];
            if codes_of_length > 0 && code >= first_code && code - first_code < codes_of_length {
                let symbol = SYMBOLS_IN_HUFFMAN_CODE_ORDER[FIRST_SYMBOL_INDEX_OF_LENGTH[code_length] as usize + (code - first_code) as usize];
                if symbol == END_OF_STRING_SYMBOL {
                    return Err(Error("EOS in a Huffman string"));
                }
                output.push(symbol as u8);
                code = 0;
                code_length = 0;
            }
        }
    }
    let padding_is_short_and_all_ones = code_length <= 7 && code == (1u32 << code_length) - 1;
    if !padding_is_short_and_all_ones {
        return Err(Error("bad Huffman padding"));
    }
    Ok(())
}

pub fn huffman_encode(input: &[u8], output: &mut Vec<u8>) {
    let mut pending: u64 = 0;
    let mut pending_bits: u32 = 0;
    for &byte in input {
        let (code, code_length) = HUFFMAN_CODES[byte as usize];
        pending = (pending << code_length) | code as u64;
        pending_bits += code_length as u32;
        while pending_bits >= 8 {
            pending_bits -= 8;
            output.push((pending >> pending_bits) as u8);
        }
        pending &= (1u64 << pending_bits) - 1;
    }
    if pending_bits > 0 {
        let padding_bits = 8 - pending_bits;
        output.push(((pending << padding_bits) | ((1u64 << padding_bits) - 1)) as u8);
    }
}

fn write_integer(output: &mut Vec<u8>, value: usize, prefix_bits: u8, pattern: u8) {
    let prefix_max = (1usize << prefix_bits) - 1;
    if value < prefix_max {
        output.push(pattern | value as u8);
        return;
    }
    output.push(pattern | prefix_max as u8);
    let mut rest = value - prefix_max;
    while rest >= 128 {
        output.push((rest % 128 + 128) as u8);
        rest /= 128;
    }
    output.push(rest as u8);
}

fn write_string(output: &mut Vec<u8>, text: &str) {
    write_integer(output, text.len(), 7, 0);
    output.extend_from_slice(text.as_bytes());
}

pub fn encode(fields: &[(String, String)], output: &mut Vec<u8>) {
    for (name, value) in fields {
        let name = name.to_ascii_lowercase();
        let mut whole_field_index = 0;
        let mut name_index = 0;
        for (i, (static_name, static_value)) in STATIC_TABLE.iter().enumerate() {
            if *static_name == name.as_str() {
                if name_index == 0 {
                    name_index = i + 1;
                }
                if *static_value == value.as_str() {
                    whole_field_index = i + 1;
                    break;
                }
            }
        }
        if whole_field_index > 0 {
            write_integer(output, whole_field_index, 7, INDEXED_FIELD);
        } else if name_index > 0 {
            write_integer(output, name_index, 4, LITERAL_WITHOUT_INDEXING);
            write_string(output, value);
        } else {
            output.push(LITERAL_WITHOUT_INDEXING);
            write_string(output, &name);
            write_string(output, value);
        }
    }
}

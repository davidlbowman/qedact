use crate::error::Error;

pub const BOOLEAN: u8 = 0x01;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OBJECT_IDENTIFIER: u8 = 0x06;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

pub const DER_TRUE: &[u8] = &[0xff];

pub const fn context_specific_constructed(number: u8) -> u8 {
    0xa0 | number
}

pub const fn context_specific_primitive(number: u8) -> u8 {
    0x80 | number
}

fn malformed() -> Error {
    Error::bad_certificate("malformed DER")
}

pub struct Element<'a> {
    pub tag: u8,
    pub contents: &'a [u8],
    pub encoding: &'a [u8],
}

#[derive(Clone, Copy)]
pub struct DerReader<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> DerReader<'a> {
    pub fn new(input: &'a [u8]) -> DerReader<'a> {
        DerReader { input, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.input.len()
    }

    fn peek_tag(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    pub fn element(&mut self) -> Result<Element<'a>, Error> {
        let Some((tag, start, end)) = frame::der_element(self.input, self.at) else {
            return Err(malformed());
        };
        let element = Element { tag, contents: &self.input[start..end], encoding: &self.input[self.at..end] };
        self.at = end;
        Ok(element)
    }

    pub fn element_with_tag(&mut self, tag: u8) -> Result<Element<'a>, Error> {
        let element = self.element()?;
        if element.tag != tag {
            return Err(malformed());
        }
        Ok(element)
    }

    pub fn expect(&mut self, tag: u8) -> Result<&'a [u8], Error> {
        Ok(self.element_with_tag(tag)?.contents)
    }

    pub fn optional(&mut self, tag: u8) -> Result<Option<&'a [u8]>, Error> {
        if self.peek_tag() == Some(tag) {
            return Ok(Some(self.expect(tag)?));
        }
        Ok(None)
    }

    pub fn sequence(&mut self) -> Result<DerReader<'a>, Error> {
        Ok(DerReader::new(self.expect(SEQUENCE)?))
    }

    pub fn finish(&self) -> Result<(), Error> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(malformed())
        }
    }
}

pub fn only_element(input: &[u8], tag: u8) -> Result<&[u8], Error> {
    let mut reader = DerReader::new(input);
    let contents = reader.expect(tag)?;
    reader.finish()?;
    Ok(contents)
}

pub fn unsigned_magnitude(contents: &[u8]) -> Result<&[u8], Error> {
    let is_negative = contents.first().map_or(true, |first| first & 0x80 != 0);
    if is_negative {
        return Err(malformed());
    }
    let has_leading_zero = contents.len() > 1 && contents[0] == 0;
    if has_leading_zero && contents[1] & 0x80 == 0 {
        return Err(malformed());
    }
    Ok(if has_leading_zero { &contents[1..] } else { contents })
}

pub fn small_unsigned(contents: &[u8]) -> Result<u64, Error> {
    let magnitude = unsigned_magnitude(contents)?;
    if magnitude.len() > 8 {
        return Err(malformed());
    }
    Ok(magnitude.iter().fold(0u64, |value, &byte| value * 256 + byte as u64))
}

pub fn octet_aligned_bit_string(contents: &[u8]) -> Result<&[u8], Error> {
    if contents.first() != Some(&0) {
        return Err(malformed());
    }
    Ok(&contents[1..])
}

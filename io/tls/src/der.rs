//! A DER reader over `frame::tlv`, whose proof says each element lies inside its parent.

use crate::error::Error;

pub const BOOLEAN: u8 = 0x01;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const UTF8_STRING: u8 = 0x0c;
pub const PRINTABLE_STRING: u8 = 0x13;
pub const IA5_STRING: u8 = 0x16;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

/// Context-specific tags: `[n]` constructed and primitive.
pub const fn explicit(n: u8) -> u8 {
    0xa0 | n
}
pub const fn implicit(n: u8) -> u8 {
    0x80 | n
}

/// The elements of one DER value's contents, in turn.
#[derive(Clone, Copy)]
pub struct Der<'a> {
    data: &'a [u8],
    at: usize,
}

fn bad() -> Error {
    Error::BadCertificate("malformed DER".to_string())
}

impl<'a> Der<'a> {
    pub fn new(data: &'a [u8]) -> Der<'a> {
        Der { data, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.data.len()
    }

    pub fn peek_tag(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    /// The next element: its tag, its contents, and the whole element with its header.
    pub fn next_full(&mut self) -> Result<(u8, &'a [u8], &'a [u8]), Error> {
        let Some((tag, start, end)) = frame::tlv(self.data, self.at) else {
            return Err(bad());
        };
        let whole = &self.data[self.at..end];
        let contents = &self.data[start..end];
        self.at = end;
        Ok((tag, contents, whole))
    }

    pub fn next(&mut self) -> Result<(u8, &'a [u8]), Error> {
        let (tag, contents, _) = self.next_full()?;
        Ok((tag, contents))
    }

    /// The next element's contents, which must have `tag`.
    pub fn expect(&mut self, tag: u8) -> Result<&'a [u8], Error> {
        let (t, contents) = self.next()?;
        if t != tag {
            return Err(bad());
        }
        Ok(contents)
    }

    /// The next element's contents if it has `tag`, else nothing is read.
    pub fn optional(&mut self, tag: u8) -> Result<Option<&'a [u8]>, Error> {
        if self.peek_tag() == Some(tag) {
            return Ok(Some(self.expect(tag)?));
        }
        Ok(None)
    }

    /// A SEQUENCE's contents, as a reader.
    pub fn sequence(&mut self) -> Result<Der<'a>, Error> {
        Ok(Der::new(self.expect(SEQUENCE)?))
    }

    pub fn finish(&self) -> Result<(), Error> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(bad())
        }
    }
}

/// A one-element DER value, read whole: nothing may follow it.
pub fn single(data: &[u8], tag: u8) -> Result<&[u8], Error> {
    let mut d = Der::new(data);
    let contents = d.expect(tag)?;
    d.finish()?;
    Ok(contents)
}

/// A non-negative INTEGER's magnitude, without its leading zero.
pub fn unsigned(contents: &[u8]) -> Result<&[u8], Error> {
    if contents.is_empty() || contents[0] & 0x80 != 0 {
        return Err(bad());
    }
    if contents.len() > 1 && contents[0] == 0 && contents[1] & 0x80 == 0 {
        return Err(bad());
    }
    Ok(if contents[0] == 0 && contents.len() > 1 { &contents[1..] } else { contents })
}

/// A small non-negative INTEGER.
pub fn small_unsigned(contents: &[u8]) -> Result<u64, Error> {
    let m = unsigned(contents)?;
    if m.len() > 8 {
        return Err(bad());
    }
    let mut v = 0u64;
    for &b in m {
        v = v * 256 + b as u64;
    }
    Ok(v)
}

/// A BIT STRING with no unused bits.
pub fn bit_string_bytes(contents: &[u8]) -> Result<&[u8], Error> {
    if contents.first() != Some(&0) {
        return Err(bad());
    }
    Ok(&contents[1..])
}

//! TLS's presentation language: numbers, and vectors with 1-, 2- or 3-byte lengths. Reading
//! goes through `frame::vector`, which is proved to keep each vector inside its parent.

use crate::error::{decode_error, Error};

/// Reads a message from the front.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.data.len()
    }

    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.at.min(self.data.len())..]
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.data.len() - self.at.min(self.data.len()) < n {
            return Err(decode_error("message too short"));
        }
        let out = &self.data[self.at..self.at + n];
        self.at += n;
        Ok(out)
    }

    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, Error> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u24(&mut self) -> Result<usize, Error> {
        let b = self.bytes(3)?;
        Ok((b[0] as usize) << 16 | (b[1] as usize) << 8 | b[2] as usize)
    }

    /// A vector whose length takes `width` bytes: its contents.
    pub fn vector(&mut self, width: usize) -> Result<&'a [u8], Error> {
        let Some((start, end)) = frame::vector(self.data, self.at, width) else {
            return Err(decode_error("vector runs past its message"));
        };
        self.at = end;
        Ok(&self.data[start..end])
    }

    /// A vector's contents, as a reader.
    pub fn sub(&mut self, width: usize) -> Result<Reader<'a>, Error> {
        Ok(Reader::new(self.vector(width)?))
    }

    pub fn finish(&self) -> Result<(), Error> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(decode_error("trailing bytes in message"))
        }
    }
}

/// Builds a message; vectors are opened, filled, then closed with their lengths.
#[derive(Default)]
pub struct Writer {
    pub buf: Vec<u8>,
    open: Vec<(usize, usize)>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    pub fn u8(&mut self, v: u8) -> &mut Writer {
        self.buf.push(v);
        self
    }

    pub fn u16(&mut self, v: u16) -> &mut Writer {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn u24(&mut self, v: usize) -> &mut Writer {
        self.buf.extend_from_slice(&[(v >> 16) as u8, (v >> 8) as u8, v as u8]);
        self
    }

    pub fn bytes(&mut self, b: &[u8]) -> &mut Writer {
        self.buf.extend_from_slice(b);
        self
    }

    /// Opens a vector with a `width`-byte length.
    pub fn open(&mut self, width: usize) -> &mut Writer {
        self.open.push((self.buf.len(), width));
        for _ in 0..width {
            self.buf.push(0);
        }
        self
    }

    pub fn close(&mut self) -> &mut Writer {
        let (at, width) = self.open.pop().expect("close without open");
        let n = self.buf.len() - at - width;
        assert!(n < 1usize << (8 * width), "vector too long");
        for i in 0..width {
            self.buf[at + i] = (n >> (8 * (width - 1 - i))) as u8;
        }
        self
    }

    /// A whole vector of bytes.
    pub fn vector(&mut self, width: usize, b: &[u8]) -> &mut Writer {
        self.open(width).bytes(b).close()
    }

    pub fn finish(self) -> Vec<u8> {
        assert!(self.open.is_empty());
        self.buf
    }
}

/// A handshake message: its type, a 3-byte length, and the body.
pub fn handshake_message(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(kind).open(3).bytes(body).close();
    w.finish()
}

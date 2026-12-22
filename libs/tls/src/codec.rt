use crate::error::{decode_error, Error};

pub const HANDSHAKE_HEADER_LENGTH: usize = 4;

#[derive(Clone, Copy)]
pub struct Reader<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a [u8]) -> Reader<'a> {
        Reader { input, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.input.len()
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], Error> {
        if self.input.len() - self.at.min(self.input.len()) < count {
            return Err(decode_error("message too short"));
        }
        let bytes = &self.input[self.at..self.at + count];
        self.at += count;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, Error> {
        let bytes = self.bytes(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub fn vector(&mut self, width: usize) -> Result<&'a [u8], Error> {
        let Some((start, end)) = frame::vector(self.input, self.at, width) else {
            return Err(decode_error("vector runs past its message"));
        };
        self.at = end;
        Ok(&self.input[start..end])
    }

    pub fn vector_reader(&mut self, width: usize) -> Result<Reader<'a>, Error> {
        Ok(Reader::new(self.vector(width)?))
    }

    pub fn u16_vector(&mut self, width: usize) -> Result<Vec<u16>, Error> {
        let mut list = self.vector_reader(width)?;
        let mut values = Vec::new();
        while !list.is_empty() {
            values.push(list.u16()?);
        }
        Ok(values)
    }

    pub fn finish(&self) -> Result<(), Error> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(decode_error("trailing bytes in message"))
        }
    }
}

pub fn read_whole<'a, T>(input: &'a [u8], read: impl FnOnce(&mut Reader<'a>) -> Result<T, Error>) -> Result<T, Error> {
    let mut reader = Reader::new(input);
    let value = read(&mut reader)?;
    reader.finish()?;
    Ok(value)
}

#[derive(Default)]
pub struct Writer {
    output: Vec<u8>,
    open_vectors: Vec<(usize, usize)>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    pub fn u8(&mut self, value: u8) -> &mut Writer {
        self.output.push(value);
        self
    }

    pub fn u16(&mut self, value: u16) -> &mut Writer {
        self.output.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Writer {
        self.output.extend_from_slice(bytes);
        self
    }

    pub fn begin_vector(&mut self, width: usize) -> &mut Writer {
        self.open_vectors.push((self.output.len(), width));
        self.output.resize(self.output.len() + width, 0);
        self
    }

    pub fn end_vector(&mut self) -> &mut Writer {
        let (at, width) = self.open_vectors.pop().expect("end_vector without begin_vector");
        let length = self.output.len() - at - width;
        assert!(length < 1usize << (8 * width), "vector too long");
        for i in 0..width {
            self.output[at + i] = (length >> (8 * (width - 1 - i))) as u8;
        }
        self
    }

    pub fn vector(&mut self, width: usize, contents: &[u8]) -> &mut Writer {
        self.begin_vector(width).bytes(contents).end_vector()
    }

    pub fn finish(self) -> Vec<u8> {
        assert!(self.open_vectors.is_empty());
        self.output
    }
}

pub fn handshake_message(message_type: u8, body: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u8(message_type).vector(3, body);
    writer.finish()
}

pub fn handshake_body(message: &[u8]) -> &[u8] {
    &message[HANDSHAKE_HEADER_LENGTH..]
}

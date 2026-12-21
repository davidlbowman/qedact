//! Writing protobuf messages, field by field, with the verified writers of `wire`.

/// A message being written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message(pub Vec<u8>);

impl Message {
    pub fn new() -> Message {
        Message(Vec::new())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    fn key(&mut self, number: u64, wire_type: u8) {
        if number >= 1 && number <= wire::MAX_FIELD && wire_type < 8 {
            wire::write_key(&mut self.0, number, wire_type);
        } else {
            panic!("field number out of range");
        }
    }

    pub fn varint(&mut self, number: u64, value: u64) -> &mut Message {
        if number >= 1 && number <= wire::MAX_FIELD {
            wire::write_varint_field(&mut self.0, number, value);
        } else {
            panic!("field number out of range");
        }
        self
    }

    pub fn bytes(&mut self, number: u64, payload: &[u8]) -> &mut Message {
        if number >= 1 && number <= wire::MAX_FIELD {
            wire::write_bytes_field(&mut self.0, number, payload);
        } else {
            panic!("field number out of range");
        }
        self
    }

    pub fn string(&mut self, number: u64, text: &str) -> &mut Message {
        self.bytes(number, text.as_bytes())
    }

    pub fn message(&mut self, number: u64, inner: &Message) -> &mut Message {
        self.bytes(number, &inner.0)
    }

    pub fn fixed64(&mut self, number: u64, value: u64) -> &mut Message {
        self.key(number, 1);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn fixed32(&mut self, number: u64, value: u32) -> &mut Message {
        self.key(number, 5);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn double(&mut self, number: u64, value: f64) -> &mut Message {
        self.fixed64(number, value.to_bits())
    }

    /// Bytes that already are whole fields.
    pub fn raw(&mut self, fields: &[u8]) -> &mut Message {
        self.0.extend_from_slice(fields);
        self
    }

    /// A `KeyValue` whose value is the string `value`, in field `number`.
    pub fn string_attribute(&mut self, number: u64, key: &str, value: &str) -> &mut Message {
        let mut any = Message::new();
        any.string(1, value);
        let mut kv = Message::new();
        kv.string(1, key).message(2, &any);
        self.message(number, &kv)
    }

    /// A `KeyValue` whose value is the integer `value`, in field `number`.
    pub fn int_attribute(&mut self, number: u64, key: &str, value: i64) -> &mut Message {
        let mut any = Message::new();
        any.varint(3, value as u64);
        let mut kv = Message::new();
        kv.string(1, key).message(2, &any);
        self.message(number, &kv)
    }

    /// A `KeyValue` whose value is the double `value`, in field `number`.
    pub fn double_attribute(&mut self, number: u64, key: &str, value: f64) -> &mut Message {
        let mut any = Message::new();
        any.double(4, value);
        let mut kv = Message::new();
        kv.string(1, key).message(2, &any);
        self.message(number, &kv)
    }
}

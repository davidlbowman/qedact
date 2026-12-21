use crate::schema::{any_value, field_number, wire_type};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message(Vec<u8>);

fn out_of_range(number: u64) -> ! {
    panic!("field number {number} out of range")
}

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
            out_of_range(number);
        }
    }

    pub fn varint(&mut self, number: u64, value: u64) -> &mut Message {
        if number >= 1 && number <= wire::MAX_FIELD {
            wire::write_varint_field(&mut self.0, number, value);
        } else {
            out_of_range(number);
        }
        self
    }

    pub fn bytes(&mut self, number: u64, payload: &[u8]) -> &mut Message {
        if number >= 1 && number <= wire::MAX_FIELD {
            wire::write_bytes_field(&mut self.0, number, payload);
        } else {
            out_of_range(number);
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
        self.key(number, wire_type::FIXED64);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn fixed32(&mut self, number: u64, value: u32) -> &mut Message {
        self.key(number, wire_type::FIXED32);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn double(&mut self, number: u64, value: f64) -> &mut Message {
        self.fixed64(number, value.to_bits())
    }

    pub fn raw(&mut self, whole_fields: &[u8]) -> &mut Message {
        self.0.extend_from_slice(whole_fields);
        self
    }

    fn attribute(&mut self, number: u64, key: &str, value: &Message) -> &mut Message {
        let mut key_value = Message::new();
        key_value.string(field_number::KEY, key).message(field_number::VALUE, value);
        self.message(number, &key_value)
    }

    pub fn string_attribute(&mut self, number: u64, key: &str, value: &str) -> &mut Message {
        let mut any = Message::new();
        any.string(any_value::STRING, value);
        self.attribute(number, key, &any)
    }

    pub fn int_attribute(&mut self, number: u64, key: &str, value: i64) -> &mut Message {
        let mut any = Message::new();
        any.varint(any_value::INT, value as u64);
        self.attribute(number, key, &any)
    }

    pub fn double_attribute(&mut self, number: u64, key: &str, value: f64) -> &mut Message {
        let mut any = Message::new();
        any.double(any_value::DOUBLE, value);
        self.attribute(number, key, &any)
    }
}

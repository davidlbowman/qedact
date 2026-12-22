use crate::schema::wire_type;

pub struct Message(protobuf::Encoded);

fn out_of_range(number: u64) -> ! {
    panic!("field number {number} out of range")
}

impl Clone for Message {
    fn clone(&self) -> Message {
        let mut copy = Message::new();
        copy.append(self);
        copy
    }
}

impl Default for Message {
    fn default() -> Message {
        Message::new()
    }
}

impl PartialEq for Message {
    fn eq(&self, other: &Message) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl core::fmt::Debug for Message {
    fn fmt(&self, formatter: &mut core::fmt::Formatter) -> core::fmt::Result {
        formatter.debug_tuple("Message").field(&self.as_bytes()).finish()
    }
}

impl Message {
    pub fn new() -> Message {
        Message(protobuf::Encoded::new())
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0.into_bytes()
    }

    pub fn varint(&mut self, number: u64, value: u64) -> &mut Message {
        if protobuf::is_field_number(number) {
            self.0.push_varint_field(number, value);
        } else {
            out_of_range(number);
        }
        self
    }

    pub fn bytes(&mut self, number: u64, payload: &[u8]) -> &mut Message {
        if protobuf::is_field_number(number) {
            self.0.push_bytes_field(number, payload);
        } else {
            out_of_range(number);
        }
        self
    }

    pub fn string(&mut self, number: u64, text: &str) -> &mut Message {
        self.bytes(number, text.as_bytes())
    }

    pub fn message(&mut self, number: u64, inner: &Message) -> &mut Message {
        if protobuf::is_field_number(number) {
            self.0.push_message(number, &inner.0);
        } else {
            out_of_range(number);
        }
        self
    }

    fn fixed_width(&mut self, number: u64, wire_type: u8, little_endian: &[u8]) -> &mut Message {
        let mut field = Vec::new();
        if protobuf::is_field_number(number) && wire_type < 8 {
            protobuf::write_key(&mut field, number, wire_type);
        } else {
            out_of_range(number);
        }
        field.extend_from_slice(little_endian);
        if !self.0.push_fields(&field) {
            panic!("a fixed-width field of {} bytes is not one whole field", little_endian.len());
        }
        self
    }

    pub fn fixed64(&mut self, number: u64, value: u64) -> &mut Message {
        self.fixed_width(number, wire_type::FIXED64, &value.to_le_bytes())
    }

    pub fn fixed32(&mut self, number: u64, value: u32) -> &mut Message {
        self.fixed_width(number, wire_type::FIXED32, &value.to_le_bytes())
    }

    pub fn double(&mut self, number: u64, value: f64) -> &mut Message {
        self.fixed64(number, value.to_bits())
    }

    pub fn append(&mut self, other: &Message) -> &mut Message {
        self.0.push_encoded(&other.0);
        self
    }

    #[must_use]
    pub fn whole_fields(&mut self, whole_fields: &[u8]) -> bool {
        self.0.push_fields(whole_fields)
    }
}

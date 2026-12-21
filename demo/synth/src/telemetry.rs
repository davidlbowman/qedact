use otlp::Message;

pub mod span_kind {
    pub const INTERNAL: u64 = 1;
    pub const SERVER: u64 = 2;
    pub const CLIENT: u64 = 3;
    pub const PRODUCER: u64 = 4;
}

pub mod status_code {
    pub const OK: u64 = 1;
    pub const ERROR: u64 = 2;
}

pub mod severity {
    pub const DEBUG: u64 = 5;
    pub const INFO: u64 = 9;
    pub const WARN: u64 = 13;
    pub const ERROR: u64 = 17;
}

pub fn string_value(text: &str) -> Message {
    let mut value = Message::new();
    value.string(1, text);
    value
}

pub fn key_value(key: &str, value: &Message) -> Message {
    let mut pair = Message::new();
    pair.string(1, key).message(2, value);
    pair
}

pub fn array_value(items: &[Message]) -> Message {
    wrapped_list(5, items)
}

pub fn map_value(pairs: &[Message]) -> Message {
    wrapped_list(6, pairs)
}

fn wrapped_list(any_value_field: u64, entries: &[Message]) -> Message {
    let mut list = Message::new();
    for entry in entries {
        list.message(1, entry);
    }
    let mut value = Message::new();
    value.message(any_value_field, &list);
    value
}

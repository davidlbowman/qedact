pub mod export_request {
    pub const RESOURCE_ITEMS: u64 = 1;
}

pub mod resource_items {
    pub const RESOURCE: u64 = 1;
    pub const SCOPE_ITEMS: u64 = 2;
}

pub mod scope_items {
    pub const SCOPE: u64 = 1;
    pub const ITEMS: u64 = 2;
}

pub mod resource {
    pub const ATTRIBUTES: u64 = 1;
}

pub mod scope {
    pub const NAME: u64 = 1;
    pub const VERSION: u64 = 2;
}

pub mod span {
    pub const TRACE_ID: u64 = 1;
    pub const SPAN_ID: u64 = 2;
    pub const PARENT_SPAN_ID: u64 = 4;
    pub const NAME: u64 = 5;
    pub const KIND: u64 = 6;
    pub const START_TIME: u64 = 7;
    pub const END_TIME: u64 = 8;
    pub const ATTRIBUTES: u64 = 9;
    pub const EVENTS: u64 = 11;
    pub const STATUS: u64 = 15;
}

pub mod event {
    pub const TIME: u64 = 1;
    pub const NAME: u64 = 2;
    pub const ATTRIBUTES: u64 = 3;
}

pub mod status {
    pub const MESSAGE: u64 = 2;
    pub const CODE: u64 = 3;
}

pub mod log_record {
    pub const TIME: u64 = 1;
    pub const SEVERITY_NUMBER: u64 = 2;
    pub const SEVERITY_TEXT: u64 = 3;
    pub const BODY: u64 = 5;
    pub const ATTRIBUTES: u64 = 6;
    pub const TRACE_ID: u64 = 9;
    pub const SPAN_ID: u64 = 10;
    pub const OBSERVED_TIME: u64 = 11;
    pub const EVENT_NAME: u64 = 12;
}

pub mod key_value {
    pub const KEY: u64 = 1;
    pub const VALUE: u64 = 2;
}

pub mod any_value {
    pub const STRING: u64 = 1;
    pub const BOOL: u64 = 2;
    pub const INT: u64 = 3;
    pub const DOUBLE: u64 = 4;
    pub const ARRAY: u64 = 5;
    pub const KEY_VALUE_LIST: u64 = 6;
    pub const BYTES: u64 = 7;
    pub const STRING_INDEX: u64 = 8;
    pub(crate) const NAMES: [&str; 7] = ["string_value", "bool_value", "int_value", "double_value", "array_value", "kvlist_value", "bytes_value"];

    pub(crate) fn wire_type_of(member: u64) -> Option<u8> {
        use crate::schema::wire_type::*;
        match member {
            STRING | ARRAY | KEY_VALUE_LIST | BYTES => Some(LENGTH_DELIMITED),
            BOOL | INT | STRING_INDEX => Some(VARINT),
            DOUBLE => Some(FIXED64),
            _ => None,
        }
    }
}

pub mod list {
    pub const VALUES: u64 = 1;
}

pub mod metric {
    pub const NAME: u64 = 1;
    pub const DESCRIPTION: u64 = 2;
    pub const UNIT: u64 = 3;
    pub const GAUGE: u64 = 5;
    pub const SUM: u64 = 7;
    pub const HISTOGRAM: u64 = 9;
}

pub mod metric_data {
    pub const DATA_POINTS: u64 = 1;
    pub const AGGREGATION_TEMPORALITY: u64 = 2;
    pub const IS_MONOTONIC: u64 = 3;
    pub const CUMULATIVE: u64 = 2;
}

pub mod number_point {
    pub const START_TIME: u64 = 2;
    pub const TIME: u64 = 3;
    pub const AS_DOUBLE: u64 = 4;
    pub const ATTRIBUTES: u64 = 7;
}

pub mod histogram_point {
    pub const START_TIME: u64 = 2;
    pub const TIME: u64 = 3;
    pub const COUNT: u64 = 4;
    pub const SUM: u64 = 5;
    pub const BUCKET_COUNTS: u64 = 6;
    pub const EXPLICIT_BOUNDS: u64 = 7;
    pub const ATTRIBUTES: u64 = 9;
}

pub(crate) mod partial_success {
    pub const IN_RESPONSE: u64 = 1;
    pub const REJECTED_COUNT: u64 = 1;
    pub const ERROR_MESSAGE: u64 = 2;
}

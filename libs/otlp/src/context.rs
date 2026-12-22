use otlp_walk::{read_records, MessageType, Record};

use crate::field::{any_value, key_value, log_record, resource, resource_items, span};
use crate::schema::{wire_type, Signal};

#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    pub signal: Signal,
    pub service: String,
    pub instance: String,
    pub trace_id: String,
    pub span_id: String,
    pub code_location: String,
}

impl Context {
    pub(crate) fn new(signal: Signal) -> Context {
        Context {
            signal,
            service: String::new(),
            instance: String::new(),
            trace_id: String::new(),
            span_id: String::new(),
            code_location: String::new(),
        }
    }
    fn enter_record(&mut self, input: &[u8], records: &[Record], trace_id_field: u64, span_id_field: u64, attributes_field: u64) {
        self.trace_id = last_id(input, records, trace_id_field);
        self.span_id = last_id(input, records, span_id_field);
        self.code_location = code_location(input, records, attributes_field);
    }
}

fn payload<'a>(input: &'a [u8], record: &Record) -> &'a [u8] {
    &input[record.payload_start..record.end]
}

fn is_length_delimited(record: &Record) -> bool {
    record.wire == wire_type::LENGTH_DELIMITED
}

fn merged_payloads(input: &[u8], records: &[Record], number: u64) -> Vec<u8> {
    let mut merged = Vec::new();
    for record in records.iter().filter(|record| record.number == number && is_length_delimited(record)) {
        merged.extend_from_slice(payload(input, record));
    }
    merged
}

fn scalar_text(any: &[u8]) -> Option<String> {
    let mut scalar = None;
    if let Some(members) = read_records(any) {
        for member in members.iter().filter(|member| any_value::wire_type_of(member.number).is_some()) {
            scalar = match (member.number, member.wire) {
                (any_value::STRING, wire_type::LENGTH_DELIMITED) => core::str::from_utf8(payload(any, member)).ok().map(str::to_string),
                (any_value::INT, wire_type::VARINT) => Some((member.varint as i64).to_string()),
                _ => None,
            };
        }
    }
    scalar
}

fn last_attribute_value(input: &[u8], fields: &[Record], attributes_field: u64, name: &str) -> Option<String> {
    let mut found = None;
    for field in fields.iter().filter(|field| field.number == attributes_field && is_length_delimited(field)) {
        let key_value = payload(input, field);
        let Some(parts) = read_records(key_value) else {
            continue;
        };
        let key = parts.iter().filter(|part| part.number == key_value::KEY && is_length_delimited(part)).last().map(|part| payload(key_value, part));
        if key != Some(name.as_bytes()) {
            continue;
        }
        found = scalar_text(&merged_payloads(key_value, &parts, key_value::VALUE));
    }
    found
}

fn resource_attribute(resource: &[u8], name: &str) -> Option<String> {
    last_attribute_value(resource, &read_records(resource)?, resource::ATTRIBUTES, name)
}

fn last_id(input: &[u8], fields: &[Record], number: u64) -> String {
    fields.iter().filter(|field| field.number == number && is_length_delimited(field)).last().map(|field| hex::encode(payload(input, field))).unwrap_or_default()
}

fn code_location(input: &[u8], fields: &[Record], attributes_field: u64) -> String {
    let first_present = |names: &[&str]| names.iter().find_map(|name| last_attribute_value(input, fields, attributes_field, name)).filter(|value| !value.is_empty());
    let path = first_present(&["code.file.path", "code.filepath"]);
    let line = first_present(&["code.line.number", "code.lineno"]);
    let function = first_present(&["code.function.name", "code.function"]).map(|function| match first_present(&["code.namespace"]) {
        Some(namespace) if !function.contains(namespace.as_str()) => format!("{namespace}.{function}"),
        _ => function,
    });
    let mut location = String::new();
    if let Some(path) = path {
        location.push_str(&path);
        if let Some(line) = line {
            location.push(':');
            location.push_str(&line);
        }
    }
    match function {
        Some(function) if location.is_empty() => function,
        Some(function) => format!("{location} ({function})"),
        None => location,
    }
}

pub(crate) fn message_context(message_type: MessageType, input: &[u8], records: &[Record], outer: &Context) -> Option<Context> {
    let mut context = outer.clone();
    match message_type {
        MessageType::ResourceSpans | MessageType::ResourceLogs | MessageType::ResourceMetrics => {
            let resource = merged_payloads(input, records, resource_items::RESOURCE);
            context.service = resource_attribute(&resource, "service.name").unwrap_or_default();
            context.instance = resource_attribute(&resource, "service.instance.id").unwrap_or_default();
        }
        MessageType::Span => context.enter_record(input, records, span::TRACE_ID, span::SPAN_ID, span::ATTRIBUTES),
        MessageType::LogRecord => context.enter_record(input, records, log_record::TRACE_ID, log_record::SPAN_ID, log_record::ATTRIBUTES),
        _ => return None,
    }
    Some(context)
}

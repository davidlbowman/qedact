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

fn payload<'input>(input: &'input [u8], record: &Record) -> &'input [u8] {
    &input[record.payload_start..record.end]
}

fn payloads_of<'input>(input: &'input [u8], records: &'input [Record], number: u64) -> impl Iterator<Item = &'input [u8]> {
    records.iter().filter(move |record| record.number == number && record.wire == wire_type::LENGTH_DELIMITED).map(move |record| payload(input, record))
}

fn merged_payloads(input: &[u8], records: &[Record], number: u64) -> Vec<u8> {
    let mut merged = Vec::new();
    for payload in payloads_of(input, records, number) {
        merged.extend_from_slice(payload);
    }
    merged
}

fn scalar_text(any: &[u8]) -> Option<String> {
    let mut scalar = None;
    if let Some(members) = read_records(any) {
        for member in members.iter().filter(|member| any_value::is_member(member.number)) {
            scalar = match (member.number, member.wire) {
                (any_value::STRING, wire_type::LENGTH_DELIMITED) => core::str::from_utf8(payload(any, member)).ok().map(str::to_string),
                (any_value::INT, wire_type::VARINT) => Some((member.varint as i64).to_string()),
                _ => None,
            };
        }
    }
    scalar
}

struct Attribute<'input> {
    key_value: &'input [u8],
    parts: Vec<Record>,
}

impl Attribute<'_> {
    fn key(&self) -> Option<&[u8]> {
        payloads_of(self.key_value, &self.parts, key_value::KEY).last()
    }

    fn scalar_value(&self) -> Option<String> {
        scalar_text(&merged_payloads(self.key_value, &self.parts, key_value::VALUE))
    }
}

fn attributes<'input>(input: &'input [u8], fields: &'input [Record], attributes_field: u64) -> impl Iterator<Item = Attribute<'input>> {
    payloads_of(input, fields, attributes_field).filter_map(|key_value| read_records(key_value).map(|parts| Attribute { key_value, parts }))
}

fn last_attribute_value(input: &[u8], fields: &[Record], attributes_field: u64, name: &str) -> Option<String> {
    let mut found = None;
    for attribute in attributes(input, fields, attributes_field) {
        if attribute.key() == Some(name.as_bytes()) {
            found = attribute.scalar_value();
        }
    }
    found
}

fn resource_attribute(resource: &[u8], name: &str) -> Option<String> {
    last_attribute_value(resource, &read_records(resource)?, resource::ATTRIBUTES, name)
}

fn last_id(input: &[u8], fields: &[Record], number: u64) -> String {
    payloads_of(input, fields, number).last().map(hex::encode).unwrap_or_default()
}

const CODE_ATTRIBUTES: [&str; 7] = ["code.file.path", "code.filepath", "code.line.number", "code.lineno", "code.function.name", "code.function", "code.namespace"];

fn code_location(input: &[u8], fields: &[Record], attributes_field: u64) -> String {
    let mut values: [Option<String>; CODE_ATTRIBUTES.len()] = Default::default();
    for attribute in attributes(input, fields, attributes_field) {
        let key = attribute.key();
        if let Some(slot) = CODE_ATTRIBUTES.iter().position(|name| key == Some(name.as_bytes())) {
            values[slot] = attribute.scalar_value();
        }
    }
    let value_of = |name: &&str| CODE_ATTRIBUTES.iter().position(|known| known == name).and_then(|slot| values[slot].clone());
    let first_present = |names: &[&str]| names.iter().find_map(value_of).filter(|value| !value.is_empty());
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
    if !matches!(message_type, MessageType::ResourceSpans | MessageType::ResourceLogs | MessageType::ResourceMetrics | MessageType::Span | MessageType::LogRecord) {
        return None;
    }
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

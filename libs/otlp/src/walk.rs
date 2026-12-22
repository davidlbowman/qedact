use crate::encode::Message;
use crate::field::{any_value, key_value, list, log_record, resource, resource_items, span};
use crate::schema::{wire_type, Field, Kind, MessageType, Signal};

pub const MAX_NESTING: usize = 64;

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
    fn new(signal: Signal) -> Context {
        Context {
            signal,
            service: String::new(),
            instance: String::new(),
            trace_id: String::new(),
            span_id: String::new(),
            code_location: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRule {
    Scan,
    Skip,
    Redact,
}

pub trait Visitor {
    fn key_rule(&self, key: &str) -> KeyRule;
    fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String>;
    fn visit_key(&mut self, context: &Context, field: &str, key: &str) -> Option<String>;
    fn redaction(&mut self, context: &Context, field: &str) -> Option<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed(&'static str),
    TooDeep,
}

const WRONG_WIRE_TYPE: Error = Error::Malformed("field of the wrong wire type");
const NOT_ONE_WHOLE_FIELD: Error = Error::Malformed("a copied field is not one whole field");

pub fn rewrite(signal: Signal, input: &[u8], visitor: &mut dyn Visitor) -> Result<Vec<u8>, Error> {
    let mut context = Context::new(signal);
    let mut walker = Walker { visitor };
    Ok(walker.message(signal.request_type(), input, &mut context)?.into_bytes())
}

#[derive(Clone, Copy, Debug)]
struct RawField {
    number: u64,
    wire_type: u8,
    varint_value: u64,
    key_start: usize,
    payload_start: usize,
    end: usize,
}

impl RawField {
    fn payload<'a>(&self, input: &'a [u8]) -> &'a [u8] {
        &input[self.payload_start..self.end]
    }

    fn whole<'a>(&self, input: &'a [u8]) -> &'a [u8] {
        &input[self.key_start..self.end]
    }

    fn is_length_delimited(&self) -> bool {
        self.wire_type == wire_type::LENGTH_DELIMITED
    }

    fn copy_into(&self, input: &[u8], output: &mut Message) -> Result<(), Error> {
        if output.whole_fields(self.whole(input)) {
            Ok(())
        } else {
            Err(NOT_ONE_WHOLE_FIELD)
        }
    }
}

fn read_fields(input: &[u8]) -> Result<Vec<RawField>, Error> {
    let mut fields = Vec::new();
    let mut at = 0;
    while at < input.len() {
        let Some((number, wire_type, varint_value, payload_start, end)) = protobuf::read_field(&input[at..]) else {
            return Err(Error::Malformed("bad wire format"));
        };
        fields.push(RawField { number, wire_type, varint_value, key_start: at, payload_start: at + payload_start, end: at + end });
        at += end;
    }
    Ok(fields)
}

fn utf8(bytes: &[u8]) -> Result<&str, Error> {
    core::str::from_utf8(bytes).map_err(|_| Error::Malformed("string is not UTF-8"))
}

fn wire_type_fits(kind: Kind, repeated: bool, wire: u8) -> bool {
    match kind {
        Kind::Number(expected) => wire == expected || (repeated && wire == wire_type::LENGTH_DELIMITED),
        _ => wire == wire_type::LENGTH_DELIMITED,
    }
}

fn merged_payloads(input: &[u8], fields: &[RawField], number: u64) -> Vec<u8> {
    let mut merged = Vec::new();
    for field in fields.iter().filter(|field| field.number == number) {
        merged.extend_from_slice(field.payload(input));
    }
    merged
}

fn scalar_text(any: &[u8]) -> Option<String> {
    let mut scalar = None;
    if let Ok(members) = read_fields(any) {
        for member in members.iter().filter(|member| any_value::wire_type_of(member.number).is_some()) {
            scalar = match (member.number, member.wire_type) {
                (any_value::STRING, wire_type::LENGTH_DELIMITED) => core::str::from_utf8(member.payload(any)).ok().map(str::to_string),
                (any_value::INT, wire_type::VARINT) => Some((member.varint_value as i64).to_string()),
                _ => None,
            };
        }
    }
    scalar
}

fn last_attribute_value(input: &[u8], fields: &[RawField], attributes_field: u64, name: &str) -> Option<String> {
    let mut found = None;
    for field in fields.iter().filter(|field| field.number == attributes_field && field.is_length_delimited()) {
        let key_value = field.payload(input);
        let Ok(parts) = read_fields(key_value) else {
            continue;
        };
        let key = parts.iter().filter(|part| part.number == key_value::KEY && part.is_length_delimited()).last().map(|part| part.payload(key_value));
        if key != Some(name.as_bytes()) {
            continue;
        }
        found = scalar_text(&merged_payloads(key_value, &parts, key_value::VALUE));
    }
    found
}

fn resource_attribute(resource: &[u8], name: &str) -> Option<String> {
    last_attribute_value(resource, &read_fields(resource).ok()?, resource::ATTRIBUTES, name)
}

fn last_id(input: &[u8], fields: &[RawField], number: u64) -> String {
    fields.iter().filter(|field| field.number == number && field.is_length_delimited()).last().map(|field| hex::encode(field.payload(input))).unwrap_or_default()
}

fn code_location(input: &[u8], fields: &[RawField], attributes_field: u64) -> String {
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

struct Walker<'v> {
    visitor: &'v mut dyn Visitor,
}

impl<'v> Walker<'v> {
    fn message(&mut self, message_type: MessageType, input: &[u8], context: &mut Context) -> Result<Message, Error> {
        let fields = read_fields(input)?;
        let changes_context = message_type.sets_resource_context() || message_type.sets_record_context();
        let saved = if changes_context { Some(context.clone()) } else { None };
        if message_type.sets_resource_context() {
            let resource = merged_payloads(input, &fields, resource_items::RESOURCE);
            context.service = resource_attribute(&resource, "service.name").unwrap_or_default();
            context.instance = resource_attribute(&resource, "service.instance.id").unwrap_or_default();
        } else if message_type.sets_record_context() {
            let (trace_id_field, span_id_field, attributes_field) = if message_type == MessageType::Span {
                (span::TRACE_ID, span::SPAN_ID, span::ATTRIBUTES)
            } else {
                (log_record::TRACE_ID, log_record::SPAN_ID, log_record::ATTRIBUTES)
            };
            context.trace_id = last_id(input, &fields, trace_id_field);
            context.span_id = last_id(input, &fields, span_id_field);
            context.code_location = code_location(input, &fields, attributes_field);
        }
        let mut output = Message::new();
        for field in message_type.fields() {
            self.field(message_type, *field, input, &fields, context, &mut output)?;
        }
        if let Some(saved) = saved {
            *context = saved;
        }
        Ok(output)
    }

    fn field(&mut self, parent: MessageType, field: Field, input: &[u8], fields: &[RawField], context: &mut Context, output: &mut Message) -> Result<(), Error> {
        let mut last = None;
        for raw in fields.iter().filter(|raw| raw.number == field.number) {
            if !wire_type_fits(field.kind, field.repeated, raw.wire_type) {
                return Err(WRONG_WIRE_TYPE);
            }
            last = Some(raw);
            if field.repeated {
                self.occurrence(parent, field.kind, input, raw, context, output)?;
            }
        }
        let Some(last) = last else {
            return Ok(());
        };
        if field.repeated {
            return Ok(());
        }
        match field.kind {
            Kind::Message(inner) => {
                let written = self.message(inner, &merged_payloads(input, fields, field.number), context)?;
                output.message(field.number, &written);
            }
            Kind::ScannedAnyValue(name) => {
                let written = self.any_value(&merged_payloads(input, fields, field.number), name, true, context, 0)?;
                output.message(field.number, &written);
            }
            _ => self.occurrence(parent, field.kind, input, last, context, output)?,
        }
        Ok(())
    }

    fn occurrence(&mut self, parent: MessageType, kind: Kind, input: &[u8], raw: &RawField, context: &mut Context, output: &mut Message) -> Result<(), Error> {
        let payload = raw.payload(input);
        match kind {
            Kind::Number(_) | Kind::Bytes => raw.copy_into(input, output)?,
            Kind::UnscannedName => {
                utf8(payload)?;
                raw.copy_into(input, output)?;
            }
            Kind::ScannedText(name) => {
                let text = utf8(payload)?;
                match self.visitor.visit_text(context, name, text) {
                    Some(replacement) => {
                        output.string(raw.number, &replacement);
                    }
                    None => raw.copy_into(input, output)?,
                }
            }
            Kind::Message(MessageType::KeyValue) => {
                let written = self.key_value(payload, parent.attributes_field_name(), true, context, 0)?;
                output.message(raw.number, &written);
            }
            Kind::Message(inner) => {
                let written = self.message(inner, payload, context)?;
                output.message(raw.number, &written);
            }
            Kind::ScannedAnyValue(name) => {
                let written = self.any_value(payload, name, true, context, 0)?;
                output.message(raw.number, &written);
            }
        }
        Ok(())
    }

    fn key_value(&mut self, input: &[u8], field_name: &str, scan: bool, context: &mut Context, depth: usize) -> Result<Message, Error> {
        let fields = read_fields(input)?;
        let mut key = "";
        for raw in &fields {
            if raw.number == key_value::KEY {
                if !raw.is_length_delimited() {
                    return Err(WRONG_WIRE_TYPE);
                }
                key = utf8(raw.payload(input))?;
            } else if raw.number == key_value::VALUE && !raw.is_length_delimited() {
                return Err(WRONG_WIRE_TYPE);
            }
        }
        let rule = self.visitor.key_rule(key);
        let shown_key = self.visitor.visit_key(context, &format!("{field_name}.key"), key).unwrap_or_else(|| key.to_string());
        let value_field_name = format!("{field_name}[{shown_key}]");
        let mut output = Message::new();
        output.string(key_value::KEY, &shown_key);
        if rule == KeyRule::Redact {
            if let Some(replacement) = self.visitor.redaction(context, &value_field_name) {
                let mut any = Message::new();
                any.string(any_value::STRING, &replacement);
                output.message(key_value::VALUE, &any);
                return Ok(output);
            }
        }
        if fields.iter().any(|raw| raw.number == key_value::VALUE) {
            let value = merged_payloads(input, &fields, key_value::VALUE);
            let written = self.any_value(&value, &value_field_name, scan && rule == KeyRule::Scan, context, depth)?;
            output.message(key_value::VALUE, &written);
        }
        Ok(output)
    }

    fn any_value(&mut self, input: &[u8], field_name: &str, scan: bool, context: &mut Context, depth: usize) -> Result<Message, Error> {
        if depth >= MAX_NESTING {
            return Err(Error::TooDeep);
        }
        let fields = read_fields(input)?;
        let mut winner: Option<usize> = None;
        let mut winner_run_start = 0;
        for (i, raw) in fields.iter().enumerate() {
            let Some(expected) = any_value::wire_type_of(raw.number) else {
                continue;
            };
            if raw.wire_type != expected {
                return Err(WRONG_WIRE_TYPE);
            }
            if winner.map(|previous| fields[previous].number) != Some(raw.number) {
                winner_run_start = i;
            }
            winner = Some(i);
        }
        let mut output = Message::new();
        let Some(winner) = winner else {
            return Ok(output);
        };
        let raw = fields[winner];
        let payload = raw.payload(input);
        match raw.number {
            any_value::STRING => {
                let text = utf8(payload)?;
                let replacement = if scan { self.visitor.visit_text(context, field_name, text) } else { None };
                match replacement {
                    Some(replacement) => {
                        output.string(any_value::STRING, &replacement);
                    }
                    None => raw.copy_into(input, &mut output)?,
                }
            }
            any_value::BYTES => {
                let replacement = match core::str::from_utf8(payload) {
                    Ok(text) if scan => self.visitor.visit_text(context, field_name, text),
                    _ => None,
                };
                match replacement {
                    Some(replacement) => {
                        output.bytes(any_value::BYTES, replacement.as_bytes());
                    }
                    None => raw.copy_into(input, &mut output)?,
                }
            }
            any_value::ARRAY | any_value::KEY_VALUE_LIST => {
                let merged = merged_payloads(input, &fields[winner_run_start..], raw.number);
                let mut list = Message::new();
                for item in read_fields(&merged)? {
                    if item.number != list::VALUES {
                        continue;
                    }
                    if !item.is_length_delimited() {
                        return Err(WRONG_WIRE_TYPE);
                    }
                    let inner = item.payload(&merged);
                    let written = if raw.number == any_value::ARRAY {
                        self.any_value(inner, &format!("{field_name}[]"), scan, context, depth + 1)?
                    } else {
                        self.key_value(inner, field_name, scan, context, depth + 1)?
                    };
                    list.message(list::VALUES, &written);
                }
                output.message(raw.number, &list);
            }
            _ => raw.copy_into(input, &mut output)?,
        }
        Ok(output)
    }
}

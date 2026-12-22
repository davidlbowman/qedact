use json::Value;

use crate::restore::{Escaping, Restoration, StreamRestorer};
use crate::values::{index_of, member_mut, number, object};

const ARGUMENTS_KEY: &str = "arguments";
const DELTA_TEXTS: [&str; 3] = ["content", "reasoning", "refusal"];
const REASONING_DETAIL_TEXTS: [(&str, &str); 4] =
    [("text", "reasoning.text"), ("summary", "reasoning.summary"), (ARGUMENTS_KEY, "reasoning.server_tool_call"), ("result", "reasoning.server_tool_call")];
const CHUNK_IDENTITY_KEYS: [&str; 4] = ["id", "object", "created", "model"];

fn restore_value(value: &mut Value, restoration: &Restoration, escaping: Escaping) {
    match value {
        Value::String(text) => *text = restoration.restore(text, escaping),
        Value::Array(items) => items.iter_mut().for_each(|item| restore_value(item, restoration, escaping)),
        Value::Object(members) => {
            for (key, member) in members.iter_mut() {
                let escaping = if key == ARGUMENTS_KEY { Escaping::InsideJsonString } else { escaping };
                restore_value(member, restoration, escaping);
            }
        }
        _ => {}
    }
}

pub fn restore_body(body: &[u8], restoration: &Restoration) -> Vec<u8> {
    if restoration.is_empty() {
        return body.to_vec();
    }
    let text = String::from_utf8_lossy(body);
    match json::parse(&text) {
        Ok(mut value) => {
            restore_value(&mut value, restoration, Escaping::Plain);
            json::to_string(&value).into_bytes()
        }
        Err(_) => restoration.restore(&text, Escaping::InsideJsonString).into_bytes(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DeltaField {
    Text(&'static str),
    Transcript,
    ReasoningDetail(u64, &'static str),
    ToolArguments(u64),
}

impl DeltaField {
    fn escaping(self) -> Escaping {
        match self {
            DeltaField::ToolArguments(_) | DeltaField::ReasoningDetail(_, ARGUMENTS_KEY) => Escaping::InsideJsonString,
            _ => Escaping::Plain,
        }
    }
}

pub struct SseRestorer<'a> {
    restoration: &'a Restoration,
    line: Vec<u8>,
    restorers: Vec<((u64, DeltaField), StreamRestorer)>,
    last_chunk: Option<Value>,
}

impl<'a> SseRestorer<'a> {
    pub fn new(restoration: &'a Restoration) -> SseRestorer<'a> {
        SseRestorer { restoration, line: Vec::new(), restorers: Vec::new(), last_chunk: None }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        if self.restoration.is_empty() {
            return bytes.to_vec();
        }
        self.line.extend_from_slice(bytes);
        let mut output = String::new();
        while let Some(newline) = self.line.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.line.drain(..=newline).collect();
            let text = String::from_utf8_lossy(&line[..newline]);
            output.push_str(&self.restore_line(text.trim_end_matches('\r')));
        }
        output.into_bytes()
    }

    pub fn finish(&mut self) -> Vec<u8> {
        if self.restoration.is_empty() {
            return Vec::new();
        }
        let mut output = String::new();
        if !self.line.is_empty() {
            let line: Vec<u8> = std::mem::take(&mut self.line);
            output.push_str(&self.restore_line(String::from_utf8_lossy(&line).trim_end_matches('\r')));
        }
        if let Some(leftover) = self.leftover_event() {
            output.push_str(&leftover);
        }
        output.into_bytes()
    }

    fn restore_line(&mut self, line: &str) -> String {
        let Some(payload) = line.strip_prefix("data:") else {
            return format!("{line}\n");
        };
        let payload = payload.trim_start();
        if payload == "[DONE]" {
            return format!("{}data: [DONE]\n", self.leftover_event().unwrap_or_default());
        }
        match json::parse(payload) {
            Ok(mut chunk) => {
                self.restore_chunk(&mut chunk);
                self.last_chunk = Some(chunk.clone());
                format!("data: {}\n", json::to_string(&chunk))
            }
            Err(_) => format!("data: {}\n", self.restoration.restore(payload, Escaping::InsideJsonString)),
        }
    }

    fn restorer(&mut self, index: u64, field: DeltaField) -> &mut StreamRestorer {
        let position = match self.restorers.iter().position(|(key, _)| *key == (index, field)) {
            Some(position) => position,
            None => {
                self.restorers.push(((index, field), StreamRestorer::new(field.escaping())));
                self.restorers.len() - 1
            }
        };
        &mut self.restorers[position].1
    }

    fn push_fragment(&mut self, index: u64, field: DeltaField, fragment: &mut String) {
        let restoration = self.restoration;
        *fragment = self.restorer(index, field).push(restoration, fragment);
    }

    fn restore_chunk(&mut self, chunk: &mut Value) {
        if let Some(error) = member_mut(chunk, "error") {
            restore_value(error, self.restoration, Escaping::Plain);
        }
        let Some(Value::Array(choices)) = member_mut(chunk, "choices") else { return };
        for choice in choices.iter_mut() {
            let index = index_of(choice);
            let finishes = matches!(choice.get("finish_reason"), Some(Value::String(_)));
            let Some(delta) = member_mut(choice, "delta") else { continue };
            for key in DELTA_TEXTS {
                if let Some(Value::String(fragment)) = member_mut(delta, key) {
                    self.push_fragment(index, DeltaField::Text(key), fragment);
                }
            }
            if let Some(Value::String(fragment)) = member_mut(delta, "audio").and_then(|audio| member_mut(audio, "transcript")) {
                self.push_fragment(index, DeltaField::Transcript, fragment);
            }
            if let Some(Value::Array(details)) = member_mut(delta, "reasoning_details") {
                for detail in details.iter_mut() {
                    let detail_index = index_of(detail);
                    for (key, _) in REASONING_DETAIL_TEXTS {
                        if let Some(Value::String(fragment)) = member_mut(detail, key) {
                            self.push_fragment(index, DeltaField::ReasoningDetail(detail_index, key), fragment);
                        }
                    }
                }
            }
            if let Some(Value::Array(calls)) = member_mut(delta, "tool_calls") {
                for call in calls.iter_mut() {
                    let call_index = index_of(call);
                    if let Some(name) = member_mut(call, "function").and_then(|function| member_mut(function, "name")) {
                        restore_value(name, self.restoration, Escaping::Plain);
                    }
                    if let Some(Value::String(fragment)) = member_mut(call, "function").and_then(|function| member_mut(function, ARGUMENTS_KEY)) {
                        self.push_fragment(index, DeltaField::ToolArguments(call_index), fragment);
                    }
                }
            }
            if finishes {
                self.flush_into(index, delta);
            }
        }
    }

    fn take_pending(&mut self, index: u64) -> Vec<(DeltaField, String)> {
        let restoration = self.restoration;
        let mut pending = Vec::new();
        for ((choice, field), restorer) in self.restorers.iter_mut() {
            if *choice == index && restorer.has_pending() {
                pending.push((*field, restorer.finish(restoration)));
            }
        }
        pending
    }

    fn flush_into(&mut self, index: u64, delta: &mut Value) {
        for (field, rest) in self.take_pending(index) {
            append_to_delta(delta, field, &rest);
        }
    }

    fn leftover_event(&mut self) -> Option<String> {
        let mut indexes: Vec<u64> = self.restorers.iter().filter(|(_, restorer)| restorer.has_pending()).map(|((index, _), _)| *index).collect();
        indexes.sort_unstable();
        indexes.dedup();
        if indexes.is_empty() {
            return None;
        }
        let mut choices = Vec::new();
        for index in indexes {
            let mut delta = object(Vec::new());
            self.flush_into(index, &mut delta);
            choices.push(object(vec![("index", number(index)), ("delta", delta), ("finish_reason", Value::Null)]));
        }
        let mut members: Vec<(String, Value)> = Vec::new();
        if let Some(Value::Object(last)) = &self.last_chunk {
            for (key, value) in last {
                if CHUNK_IDENTITY_KEYS.contains(&key.as_str()) {
                    members.push((key.clone(), value.clone()));
                }
            }
        }
        members.push(("choices".to_string(), Value::Array(choices)));
        Some(format!("data: {}\n\n", json::to_string(&Value::Object(members))))
    }
}

fn append_text(value: &mut Value, key: &str, rest: &str) {
    match member_mut(value, key) {
        Some(Value::String(text)) => text.push_str(rest),
        _ => {
            if let Value::Object(members) = value {
                members.retain(|(name, _)| name != key);
                members.push((key.to_string(), Value::String(rest.to_string())));
            }
        }
    }
}

fn append_item(delta: &mut Value, key: &str, item: Value) {
    match member_mut(delta, key) {
        Some(Value::Array(items)) => items.push(item),
        _ => {
            if let Value::Object(members) = delta {
                members.retain(|(name, _)| name != key);
                members.push((key.to_string(), Value::Array(vec![item])));
            }
        }
    }
}

fn append_to_delta(delta: &mut Value, field: DeltaField, rest: &str) {
    match field {
        DeltaField::Text(key) => append_text(delta, key, rest),
        DeltaField::Transcript => match member_mut(delta, "audio") {
            Some(audio @ Value::Object(_)) => append_text(audio, "transcript", rest),
            _ => {
                if let Value::Object(members) = delta {
                    members.retain(|(name, _)| name != "audio");
                    members.push(("audio".to_string(), object(vec![("transcript", Value::String(rest.to_string()))])));
                }
            }
        },
        DeltaField::ReasoningDetail(index, key) => {
            let detail_type = REASONING_DETAIL_TEXTS.iter().find(|(name, _)| *name == key).map_or("reasoning.text", |(_, detail_type)| detail_type);
            let detail = object(vec![("type", Value::String(detail_type.to_string())), ("index", number(index)), (key, Value::String(rest.to_string()))]);
            append_item(delta, "reasoning_details", detail);
        }
        DeltaField::ToolArguments(index) => {
            let function = object(vec![(ARGUMENTS_KEY, Value::String(rest.to_string()))]);
            append_item(delta, "tool_calls", object(vec![("index", number(index)), ("function", function)]));
        }
    }
}

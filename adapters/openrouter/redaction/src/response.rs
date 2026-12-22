use json::Value;

use crate::restore::{Escaping, Restoration, StreamRestorer};
use crate::values::{index_of, member_mut, number, object};

const ARGUMENTS_KEY: &str = "arguments";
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
    Content,
    Reasoning,
    ToolArguments(u64),
}

impl DeltaField {
    fn escaping(self) -> Escaping {
        match self {
            DeltaField::ToolArguments(_) => Escaping::InsideJsonString,
            DeltaField::Content | DeltaField::Reasoning => Escaping::Plain,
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
        let Some(Value::Array(choices)) = member_mut(chunk, "choices") else { return };
        for choice in choices.iter_mut() {
            let index = index_of(choice);
            let finishes = matches!(choice.get("finish_reason"), Some(Value::String(_)));
            let Some(delta) = member_mut(choice, "delta") else { continue };
            for (key, field) in [("content", DeltaField::Content), ("reasoning", DeltaField::Reasoning)] {
                if let Some(Value::String(fragment)) = member_mut(delta, key) {
                    self.push_fragment(index, field, fragment);
                }
            }
            if let Some(Value::Array(calls)) = member_mut(delta, "tool_calls") {
                for call in calls.iter_mut() {
                    let call_index = index_of(call);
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

fn append_to_delta(delta: &mut Value, field: DeltaField, rest: &str) {
    match field {
        DeltaField::Content => append_text(delta, "content", rest),
        DeltaField::Reasoning => append_text(delta, "reasoning", rest),
        DeltaField::ToolArguments(call_index) => {
            let call = object(vec![("index", number(call_index)), ("function", object(vec![(ARGUMENTS_KEY, Value::String(rest.to_string()))]))]);
            match member_mut(delta, "tool_calls") {
                Some(Value::Array(calls)) => calls.push(call),
                _ => {
                    if let Value::Object(members) = delta {
                        members.push(("tool_calls".to_string(), Value::Array(vec![call])));
                    }
                }
            }
        }
    }
}

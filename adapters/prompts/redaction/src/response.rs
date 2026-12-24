use std::borrow::Cow;
use std::fmt::Write;

use json::Value;
use prompt_format::{FragmentEnd, ReplyFormat, StreamFormat};

use crate::restore::{Escaping, Restoration, StreamRestorer};
use crate::written_paths::{enclosing_item, first_member_below, is_at_or_below, items_below, member_below};

const DATA: &str = "data:";
const EVENT_NAME: &str = "event:";

fn escaping_below(format: &ReplyFormat, key: &str, above: Escaping) -> Escaping {
    if format.json_members.contains(&key) { Escaping::InsideJsonString } else { above }
}

fn restore_value(format: &ReplyFormat, value: &mut Value, restoration: &Restoration, escaping: Escaping) {
    match value {
        Value::String(text) => *text = restoration.restore(text, escaping),
        Value::Array(items) => items.iter_mut().for_each(|item| restore_value(format, item, restoration, escaping)),
        Value::Object(members) => {
            for (key, member) in members.iter_mut() {
                restore_value(format, member, restoration, escaping_below(format, key, escaping));
            }
        }
        _ => {}
    }
}

pub fn restore_body(format: &ReplyFormat, body: Vec<u8>, restoration: &Restoration) -> Vec<u8> {
    if restoration.is_empty() {
        return body;
    }
    let text = String::from_utf8_lossy(&body);
    match json::parse(&text) {
        Ok(mut value) => {
            restore_value(format, &mut value, restoration, Escaping::Plain);
            json::to_string(&value).into_bytes()
        }
        Err(_) => restoration.restore(&text, Escaping::InsideJsonString).into_bytes(),
    }
}

fn indexes_of(format: &StreamFormat, value: &Value) -> Vec<u64> {
    format.index_members.iter().map(|name| value.get(name).and_then(Value::as_u64).unwrap_or(0)).collect()
}

fn indexes_below(format: &StreamFormat, above: &[u64], item: &Value) -> Vec<u64> {
    let mut indexes = above.to_vec();
    indexes.extend(indexes_of(format, item));
    indexes
}

struct Text<'value> {
    path: &'value str,
    indexes: &'value [u64],
    escaping: Escaping,
    text: &'value mut String,
}

fn visit_texts(format: &ReplyFormat, value: &mut Value, path: &str, indexes: &[u64], escaping: Escaping, visit: &mut dyn FnMut(Text)) {
    match value {
        Value::String(text) => visit(Text { path, indexes, escaping, text }),
        Value::Array(items) => {
            let path = items_below(path);
            for item in items.iter_mut() {
                let indexes = indexes_below(&format.stream, indexes, item);
                visit_texts(format, item, &path, &indexes, escaping, visit);
            }
        }
        Value::Object(members) => {
            for (key, member) in members.iter_mut() {
                visit_texts(format, member, &member_below(path, key), indexes, escaping_below(format, key, escaping), visit);
            }
        }
        _ => {}
    }
}

struct Fragments {
    path: &'static str,
    indexes: Vec<u64>,
    event_name: Option<String>,
    empty_event: Value,
    restorer: StreamRestorer,
}

impl Fragments {
    fn is_one_of(&self, path: &str, indexes: &[u64]) -> bool {
        self.path == path && self.indexes == indexes
    }

    fn are_ended_by(&self, ended: &Ended) -> bool {
        is_at_or_below(self.path, enclosing_item(ended.path)) && self.indexes.starts_with(&ended.indexes)
    }

    fn event_indexes<'fragments>(&'fragments self, format: &StreamFormat) -> &'fragments [u64] {
        &self.indexes[..format.index_members.len().min(self.indexes.len())]
    }

    fn append_to(&self, format: &StreamFormat, event: &mut Value, held: &str) {
        self.append_below(format, event, &self.empty_event, "", held);
    }

    fn append_below(&self, format: &StreamFormat, value: &mut Value, empty: &Value, path: &str, held: &str) {
        if !is_at_or_below(self.path, path) {
            return;
        }
        match (value, empty) {
            (Value::String(text), Value::String(_)) => text.push_str(held),
            (Value::Object(members), Value::Object(empty_members)) => {
                for (key, empty_member) in empty_members {
                    let path = member_below(path, key);
                    let at = members.iter().position(|(name, _)| name == key).unwrap_or_else(|| {
                        members.push((key.clone(), empty_member.clone()));
                        members.len() - 1
                    });
                    self.append_below(format, &mut members[at].1, empty_member, &path, held);
                }
            }
            (Value::Array(items), Value::Array(empty_items)) => {
                let path = items_below(path);
                for empty_item in empty_items {
                    let indexes = indexes_of(format, empty_item);
                    let at = items.iter().position(|item| indexes_of(format, item) == indexes).unwrap_or_else(|| {
                        items.push(empty_item.clone());
                        items.len() - 1
                    });
                    self.append_below(format, &mut items[at], empty_item, &path, held);
                }
            }
            (other, _) => {
                *other = empty.clone();
                self.append_below(format, other, empty, path, held);
            }
        }
    }

    fn fit_in(&self, format: &StreamFormat, event: &Value, ended: &Ended) -> bool {
        let item_path = enclosing_item(ended.path);
        let Some(member) = first_member_below(self.path, item_path) else { return false };
        item_at(format, event, "", &[], item_path, &ended.indexes).and_then(|item| item.get(member)).is_some_and(|member| matches!(member, Value::Object(_) | Value::String(_)))
    }
}

fn item_at<'value>(format: &StreamFormat, value: &'value Value, path: &str, above: &[u64], wanted_path: &str, wanted: &[u64]) -> Option<&'value Value> {
    let indexes = if path.is_empty() || path.ends_with(']') { indexes_below(format, above, value) } else { above.to_vec() };
    if path == wanted_path {
        return Some(value).filter(|_| indexes == wanted);
    }
    match value {
        Value::Array(items) => items.iter().find_map(|item| item_at(format, item, &items_below(path), &indexes, wanted_path, wanted)),
        Value::Object(members) => {
            let (key, member) = members.iter().find(|(key, _)| is_at_or_below(wanted_path, &member_below(path, key)))?;
            item_at(format, member, &member_below(path, key), &indexes, wanted_path, wanted)
        }
        _ => None,
    }
}

fn emptied(format: &StreamFormat, value: &Value, path: &str, above: &[u64], fragment_path: &str, indexes: &[u64]) -> Value {
    match value {
        Value::Object(members) if is_at_or_below(fragment_path, path) => {
            let kept = members.iter().filter_map(|(key, member)| {
                let below = member_below(path, key);
                if is_at_or_below(fragment_path, &below) {
                    return Some((key.clone(), emptied(format, member, &below, above, fragment_path, indexes)));
                }
                format.repeated_paths.contains(&below.as_str()).then(|| (key.clone(), member.clone()))
            });
            Value::Object(kept.collect())
        }
        Value::Array(items) => {
            let own = items.iter().map(|item| (item, indexes_below(format, above, item))).find(|(_, own)| indexes.starts_with(own));
            Value::Array(own.map(|(item, own)| emptied(format, item, &items_below(path), &own, fragment_path, indexes)).into_iter().collect())
        }
        _ => Value::String(String::new()),
    }
}

struct Ended {
    path: &'static str,
    indexes: Vec<u64>,
}

fn is_reached(end: &FragmentEnd, text: &Text) -> bool {
    end.path == text.path && end.value.map_or(true, |value| value == text.text.as_str())
}

pub struct SseRestorer<'restoration> {
    format: &'restoration ReplyFormat,
    restoration: &'restoration Restoration,
    line: Vec<u8>,
    event_lines: Vec<String>,
    streams: Vec<Fragments>,
}

impl<'restoration> SseRestorer<'restoration> {
    pub fn new(format: &'restoration ReplyFormat, restoration: &'restoration Restoration) -> SseRestorer<'restoration> {
        SseRestorer { format, restoration, line: Vec::new(), event_lines: Vec::new(), streams: Vec::new() }
    }

    pub fn push<'bytes>(&mut self, bytes: &'bytes [u8]) -> Cow<'bytes, [u8]> {
        if self.restoration.is_empty() {
            return Cow::Borrowed(bytes);
        }
        self.line.extend_from_slice(bytes);
        let mut output = String::new();
        let mut read = 0;
        while let Some(length) = self.line[read..].iter().position(|&byte| byte == b'\n') {
            let text = String::from_utf8_lossy(&self.line[read..read + length]).trim_end_matches('\r').to_string();
            read += length + 1;
            if text.is_empty() {
                output.push_str(&self.restore_event());
                output.push('\n');
            } else {
                self.event_lines.push(text);
            }
        }
        self.line.drain(..read);
        Cow::Owned(output.into_bytes())
    }

    pub fn finish(&mut self) -> Vec<u8> {
        if self.restoration.is_empty() {
            return Vec::new();
        }
        let last_line: Vec<u8> = std::mem::take(&mut self.line);
        if !last_line.is_empty() {
            self.event_lines.push(String::from_utf8_lossy(&last_line).trim_end_matches('\r').to_string());
        }
        let mut output = self.restore_event();
        let held = self.held_events(&|_| true);
        if !output.is_empty() && !held.is_empty() {
            output.push('\n');
        }
        output.push_str(&held);
        output.into_bytes()
    }

    fn restore_event(&mut self) -> String {
        let lines = std::mem::take(&mut self.event_lines);
        let event_name = lines.iter().find_map(|line| line.strip_prefix(EVENT_NAME)).map(|name| name.trim().to_string());
        let mut events_before = String::new();
        let mut event = String::new();
        for line in &lines {
            match line.strip_prefix(DATA) {
                Some(payload) => {
                    let restored = self.restore_payload(payload.trim_start(), event_name.as_deref(), &mut events_before);
                    let _ = writeln!(event, "{DATA} {restored}");
                }
                None => {
                    let _ = writeln!(event, "{line}");
                }
            }
        }
        events_before + &event
    }

    fn restore_payload(&mut self, payload: &str, event_name: Option<&str>, events_before: &mut String) -> String {
        if self.format.stream.end_marker == Some(payload) {
            events_before.push_str(&self.held_events(&|_| true));
            return payload.to_string();
        }
        let Ok(mut event) = json::parse(payload) else {
            return self.restoration.restore(payload, Escaping::InsideJsonString);
        };
        let received = event.clone();
        for ended in self.restore_texts(&received, &mut event, event_name) {
            self.append_what_fits(&mut event, &ended);
            events_before.push_str(&self.held_events(&|fragments| fragments.are_ended_by(&ended)));
        }
        json::to_string(&event)
    }

    fn restore_texts(&mut self, received: &Value, event: &mut Value, event_name: Option<&str>) -> Vec<Ended> {
        let (format, restoration) = (self.format, self.restoration);
        let stream = &format.stream;
        let streams = &mut self.streams;
        let mut all_ended = Vec::new();
        let indexes = indexes_of(stream, event);
        visit_texts(format, event, "", &indexes, Escaping::Plain, &mut |text| {
            if let Some(end) = stream.fragment_ends.iter().find(|end| is_reached(end, &text)) {
                let levels = enclosing_item(end.path).matches("[]").count() + 1;
                all_ended.push(Ended { path: end.path, indexes: text.indexes[..levels * stream.index_members.len()].to_vec() });
            }
            if let Some(&path) = stream.fragment_paths.iter().find(|path| **path == text.path) {
                let at = streams.iter().position(|fragments| fragments.is_one_of(path, text.indexes)).unwrap_or_else(|| {
                    streams.push(Fragments {
                        path,
                        indexes: text.indexes.to_vec(),
                        event_name: event_name.map(str::to_string),
                        empty_event: emptied(stream, received, "", &indexes, path, text.indexes),
                        restorer: StreamRestorer::new(text.escaping),
                    });
                    streams.len() - 1
                });
                *text.text = streams[at].restorer.push(restoration, text.text);
            } else if stream.whole_paths.iter().any(|whole| is_at_or_below(text.path, whole)) {
                *text.text = restoration.restore(text.text, text.escaping);
            }
        });
        all_ended
    }

    fn append_what_fits(&mut self, event: &mut Value, ended: &Ended) {
        let stream = &self.format.stream;
        for fragments in self.streams.iter_mut().filter(|fragments| fragments.restorer.has_pending() && fragments.are_ended_by(ended)) {
            if fragments.fit_in(stream, event, ended) {
                let held = fragments.restorer.finish(self.restoration);
                fragments.append_to(stream, event, &held);
            }
        }
    }

    fn held_events(&mut self, are_sent: &dyn Fn(&Fragments) -> bool) -> String {
        let stream = &self.format.stream;
        let mut held: Vec<&mut Fragments> = self.streams.iter_mut().filter(|fragments| fragments.restorer.has_pending() && are_sent(fragments)).collect();
        held.sort_by(|left, right| left.indexes.cmp(&right.indexes));
        let mut events: Vec<(Option<String>, Vec<u64>, Value)> = Vec::new();
        for fragments in held {
            let text = fragments.restorer.finish(self.restoration);
            let shares = |(name, indexes, _): &(Option<String>, Vec<u64>, Value)| *name == fragments.event_name && indexes.as_slice() == fragments.event_indexes(stream);
            match events.iter_mut().find(|event| shares(event)) {
                Some((_, _, event)) => fragments.append_to(stream, event, &text),
                None => {
                    let mut event = fragments.empty_event.clone();
                    fragments.append_to(stream, &mut event, &text);
                    events.push((fragments.event_name.clone(), fragments.event_indexes(stream).to_vec(), event));
                }
            }
        }
        let mut output = String::new();
        for (name, _, event) in events {
            if let Some(name) = name {
                let _ = writeln!(output, "{EVENT_NAME} {name}");
            }
            let _ = write!(output, "{DATA} {}\n\n", json::to_string(&event));
        }
        output
    }
}

use json::Value;
use prompt_format::{Attachments, PartList, RequestFormat};
use request_texts::{Leaf, Step};

use crate::written_paths::{items_below, member_below, pattern_steps, PatternStep};

const UNKNOWN: &str = "other";
pub const UNNAMED: &str = "*";

pub fn is_identifier(format: &RequestFormat, leaf: &Leaf) -> bool {
    let path = request_texts::written_path(&leaf.path);
    format.identifier_paths.iter().any(|identifier| identifier.as_bytes() == path.as_slice())
}

pub fn exempt_paths(format: &RequestFormat, found_attachments: &[String]) -> Vec<&'static str> {
    let payload_paths = if found_attachments.is_empty() { &[] } else { format.attachments.payload_paths };
    format.exempt_paths.iter().chain(payload_paths).copied().collect()
}

pub fn harmless_words<'request>(format: &RequestFormat, request: &'request Value) -> Vec<&'request str> {
    let mut words: Vec<&'request str> = format.harmless_words.to_vec();
    if let Value::Object(members) = request {
        for (_, schema) in members.iter().filter(|(key, _)| format.schema_members.contains(&key.as_str())) {
            add_member_names(schema, &mut words);
        }
    }
    words
}

fn add_member_names<'value>(value: &'value Value, names: &mut Vec<&'value str>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| add_member_names(item, names)),
        Value::Object(members) => {
            for (key, member) in members {
                if !names.contains(&key.as_str()) {
                    names.push(key.as_str());
                }
                add_member_names(member, names);
            }
        }
        _ => {}
    }
}

fn known_or_other<'value>(value: Option<&'value str>, is_known: impl Fn(&str) -> bool) -> &'value str {
    value.filter(|value| is_known(value)).unwrap_or(UNKNOWN)
}

fn members_named<'value>(value: &'value Value, name: &'value str) -> impl Iterator<Item = &'value Value> {
    let members: &[(String, Value)] = if let Value::Object(members) = value { members } else { &[] };
    members.iter().filter(move |(key, _)| key == name).map(|(_, member)| member)
}

struct Place<'request> {
    value: &'request Value,
    path: String,
    field: String,
}

impl<'request> Place<'request> {
    fn root(request: &'request Value) -> Place<'request> {
        Place { value: request, path: String::new(), field: String::new() }
    }

    fn members(&self, name: &'request str, shown: &str) -> Vec<Place<'request>> {
        let field = if self.path.is_empty() { shown.to_string() } else { format!("{}.{shown}", self.field) };
        members_named(self.value, name).map(|value| Place { value, path: member_below(&self.path, name), field: field.clone() }).collect()
    }

    fn item(&self, format: &RequestFormat, item: &'request Value) -> Place<'request> {
        let path = items_below(&self.path);
        let label = format.item_labels.iter().find(|label| label.path == path);
        let shown = label.map_or("", |label| known_or_other(item.get(label.member).and_then(Value::as_str), |value| label.known.contains(&value)));
        Place { value: item, path, field: format!("{}[{shown}]", self.field) }
    }

    fn items(&self) -> &'request [Value] {
        if let Value::Array(items) = self.value { items } else { &[] }
    }
}

pub fn finding_field(format: &RequestFormat, request: &Value, leaf: &Leaf) -> String {
    let mut places = vec![Place::root(request)];
    for step in &leaf.path {
        places = match step {
            Step::Member(key) => {
                let shown = if format.named_in_findings.contains(&key.as_str()) { key.as_str() } else { UNNAMED };
                places.iter().flat_map(|place| place.members(key, shown)).collect()
            }
            Step::Item(index) => places.iter().filter_map(|place| place.items().get(*index).map(|item| place.item(format, item))).collect(),
        };
    }
    places.into_iter().next().map_or_else(|| UNNAMED.to_string(), |place| place.field)
}

fn places_at<'request>(format: &RequestFormat, request: &'request Value, path: &'static str) -> Vec<Place<'request>> {
    let mut places = vec![Place::root(request)];
    for step in pattern_steps(path) {
        places = match step {
            PatternStep::Member(name) => places.iter().flat_map(|place| place.members(name, name)).collect(),
            PatternStep::Items => places.iter().flat_map(|place| place.items().iter().map(|item| place.item(format, item))).collect(),
        };
    }
    places
}

fn attachment_kind(parts: &PartList, part: &Value) -> Option<&'static str> {
    let kind = part.get(parts.kind_member).and_then(Value::as_str);
    if !kind.is_some_and(|kind| parts.text_kinds.contains(&kind)) {
        return Some(parts.attachment_kinds.iter().copied().find(|known| Some(*known) == kind).unwrap_or(UNKNOWN));
    }
    parts.payload_members.iter().copied().find(|name| members_named(part, name).next().is_some())
}

pub fn attachments(format: &RequestFormat, request: &Value) -> Vec<String> {
    let Attachments { part_lists, media_paths, .. } = &format.attachments;
    let mut found = Vec::new();
    for parts in part_lists.iter() {
        for list in places_at(format, request, parts.path) {
            found.extend(list.items().iter().filter_map(|part| attachment_kind(parts, part)).map(|kind| format!("{}[{kind}]", list.field)));
        }
    }
    for path in media_paths.iter() {
        found.extend(places_at(format, request, path).into_iter().filter(|place| !matches!(place.value, Value::Null)).map(|place| place.field));
    }
    found
}

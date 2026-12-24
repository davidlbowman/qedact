use crate::labeled_text::Span;
use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub category: String,
    pub text: String,
    pub spans: Vec<Span>,
    pub field: String,
    pub reviewed: bool,
}

pub fn to_json(item: &Item) -> String {
    let mut out = String::new();
    out.push_str("{\"id\":");
    json::write_string(&mut out, &item.id);
    out.push_str(",\"category\":");
    json::write_string(&mut out, &item.category);
    out.push_str(",\"text\":");
    json::write_string(&mut out, &item.text);
    out.push_str(",\"spans\":[");
    for (index, span) in item.spans.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"start\":{},\"end\":{},\"entity\":", span.start, span.end);
        json::write_string(&mut out, &span.entity);
        if !span.name_origin.is_empty() {
            out.push_str(",\"origin\":");
            json::write_string(&mut out, &span.name_origin);
        }
        if span.optional {
            out.push_str(",\"optional\":true");
        }
        out.push('}');
    }
    out.push(']');
    if !item.field.is_empty() {
        out.push_str(",\"field\":");
        json::write_string(&mut out, &item.field);
    }
    if !item.reviewed {
        out.push_str(",\"reviewed\":false");
    }
    out.push('}');
    out
}

pub fn from_json(line: &str) -> Result<Item, String> {
    let item = json::parse(line).map_err(|error| format!("bad JSON: {error:?}"))?;
    let string = |key: &str| item.get(key).and_then(|value| value.as_str()).map(|value| value.to_string()).ok_or_else(|| format!("missing {key}"));
    let text = string("text")?;
    let mut spans = Vec::new();
    for span in item.get("spans").and_then(|value| value.as_array()).ok_or("missing spans")? {
        let start = span.get("start").and_then(|value| value.as_u64()).ok_or("span without start")? as usize;
        let end = span.get("end").and_then(|value| value.as_u64()).ok_or("span without end")? as usize;
        if start >= end || end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(format!("span {start}..{end} doesn't fit its text"));
        }
        let entity = span.get("entity").and_then(|value| value.as_str()).ok_or("span without entity")?.to_string();
        let name_origin = span.get("origin").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let optional = span.get("optional").and_then(|value| value.as_bool()).unwrap_or(false);
        spans.push(Span { start, end, entity, name_origin, optional });
    }
    let field = item.get("field").and_then(|value| value.as_str()).unwrap_or("").to_string();
    let reviewed = item.get("reviewed").and_then(|value| value.as_bool()).unwrap_or(true);
    Ok(Item { id: string("id")?, category: string("category")?, text, spans, field, reviewed })
}

pub fn to_json_lines(items: &[Item]) -> String {
    items.iter().map(|item| to_json(item) + "\n").collect()
}

pub fn parse_items(lines: &str) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    for (line_index, line) in lines.lines().enumerate() {
        if !line.trim().is_empty() {
            items.push(from_json(line).map_err(|error| format!("line {}: {error}", line_index + 1))?);
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_field_and_review_state_only_when_they_say_something() {
        let span = Span::new(0, 3, "PERSON");
        let mut item = Item { id: "a".to_string(), category: "labs".to_string(), text: "Ada x".to_string(), spans: vec![span], field: String::new(), reviewed: true };
        assert_eq!(to_json(&item), r#"{"id":"a","category":"labs","text":"Ada x","spans":[{"start":0,"end":3,"entity":"PERSON"}]}"#);
        item.field = "log.body".to_string();
        item.reviewed = false;
        let line = to_json(&item);
        assert!(line.ends_with(r#""field":"log.body","reviewed":false}"#), "{line}");
        let read_back = from_json(&line).unwrap();
        assert_eq!((read_back.field.as_str(), read_back.reviewed, read_back.spans.len()), ("log.body", false, 1));
    }
}

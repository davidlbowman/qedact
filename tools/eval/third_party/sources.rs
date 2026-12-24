use json::Value;

use crate::python_literal;

pub struct LabeledValue {
    pub label: String,
    pub start: usize,
    pub end: usize,
}

pub struct Record {
    pub category: String,
    pub text: String,
    pub values: Vec<LabeledValue>,
    pub unplaced: usize,
}

pub type Reader = fn(&str) -> Result<Vec<Record>, String>;

pub fn reader(source: &str) -> Option<Reader> {
    match source {
        "privy" => Some(|rows| each_row(rows, privy)),
        "nemotron" => Some(|rows| each_row(rows, nemotron)),
        "gretel" => Some(|rows| each_row(rows, gretel)),
        "asq-phi" => Some(asq_phi),
        "tamarillo" => Some(|rows| each_row(rows, tamarillo)),
        "pii-trace" => Some(pii_trace),
        "egemma-secrets" => Some(|rows| each_row(rows, egemma_secrets)),
        "egemma-lookalikes" => Some(|rows| each_row(rows, egemma_lookalikes)),
        _ => None,
    }
}

fn each_row(rows: &str, read: fn(&Value) -> Result<Record, String>) -> Result<Vec<Record>, String> {
    let mut records = Vec::new();
    for (line_index, line) in rows.lines().enumerate() {
        let row = json::parse(line).map_err(|error| format!("{error:?}"));
        records.push(row.and_then(|row| read(&row)).map_err(|error| format!("line {}: {error}", line_index + 1))?);
    }
    Ok(records)
}

fn string<'object>(object: &'object Value, key: &str) -> Result<&'object str, String> {
    object.get(key).and_then(Value::as_str).ok_or_else(|| format!("missing {key}"))
}

fn number(object: &Value, key: &str) -> Result<usize, String> {
    object.get(key).and_then(Value::as_u64).map(|value| value as usize).ok_or_else(|| format!("missing {key}"))
}

fn byte_offset(text: &str, character_index: usize) -> usize {
    text.char_indices().nth(character_index).map_or(text.len(), |(offset, _)| offset)
}

fn category_name(name: &str) -> String {
    name.split(|character: char| !character.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect::<Vec<String>>().join("-")
}

fn python_list(row: &Value, key: &str) -> Result<Vec<Value>, String> {
    match json::parse(&python_literal::to_json(string(row, key)?)?).map_err(|error| format!("{key}: {error:?}"))? {
        Value::Array(items) => Ok(items),
        _ => Err(format!("{key} isn't a list")),
    }
}

fn trace_format(text: &str) -> &'static str {
    match text.trim_start().chars().next() {
        Some('{' | '[') => "json",
        Some('<') => "xml-or-html",
        Some('b') if text.starts_with("b'") => "bytes",
        _ => "sql",
    }
}

fn privy(row: &Value) -> Result<Record, String> {
    let text = string(row, "full_text")?;
    let mut spans = Vec::new();
    for span in row.get("spans").and_then(Value::as_array).ok_or("missing spans")? {
        spans.push((byte_offset(text, number(span, "start_position")?), byte_offset(text, number(span, "end_position")?)));
    }
    spans.sort();
    let kinds: Vec<&str> = string(row, "masked")?.split("{{").skip(1).filter_map(|rest| rest.split_once("}}")).map(|(kind, _)| kind).collect();
    if kinds.len() != spans.len() {
        return Err(format!("{} values but {} placeholders", spans.len(), kinds.len()));
    }
    let values = spans.into_iter().zip(kinds).map(|((start, end), kind)| LabeledValue { label: kind.to_string(), start, end }).collect();
    Ok(Record { category: trace_format(text).to_string(), text: text.to_string(), values, unplaced: 0 })
}

fn nemotron(row: &Value) -> Result<Record, String> {
    let text = string(row, "text")?;
    let mut values = Vec::new();
    for span in python_list(row, "spans")? {
        values.push(LabeledValue { label: string(&span, "label")?.to_string(), start: byte_offset(text, number(&span, "start")?), end: byte_offset(text, number(&span, "end")?) });
    }
    Ok(Record { category: category_name(string(row, "domain")?), text: text.to_string(), values, unplaced: 0 })
}

fn gretel(row: &Value) -> Result<Record, String> {
    let mut record = Record { category: category_name(string(row, "domain")?), text: string(row, "text")?.to_string(), values: Vec::new(), unplaced: 0 };
    for entity in python_list(row, "entities")? {
        let label = entity.get("types").and_then(Value::as_array).and_then(|types| types.first()).and_then(Value::as_str).ok_or("missing types")?;
        place(&mut record, label, string(&entity, "entity")?);
    }
    Ok(record)
}

fn placed(text: &str, span: &Value) -> Result<LabeledValue, String> {
    placed_as(string(span, "label")?, text, span)
}

fn placed_spans(row: &Value, text: &str) -> Result<Vec<LabeledValue>, String> {
    members(row, "spans")?.iter().map(|span| placed(text, span)).collect()
}

fn placed_as(label: &str, text: &str, span: &Value) -> Result<LabeledValue, String> {
    let value = LabeledValue { label: label.to_lowercase(), start: byte_offset(text, number(span, "start")?), end: byte_offset(text, number(span, "end")?) };
    Ok(if matches!(value.label.as_str(), "database_uri" | "secret_connection") { login_in_url(text, &value).unwrap_or(value) } else { value })
}

fn login_in_url(text: &str, url: &LabeledValue) -> Option<LabeledValue> {
    let address = &text[url.start..url.end];
    let start = address.find("://")? + "://".len();
    let end = address.rfind('@').filter(|&end| end > start)?;
    Some(LabeledValue { label: "login_in_url".to_string(), start: url.start + start, end: url.start + end })
}

fn members<'row>(row: &'row Value, key: &str) -> Result<&'row [Value], String> {
    row.get(key).and_then(Value::as_array).map(|list| list.as_slice()).ok_or_else(|| format!("missing {key}"))
}

fn tamarillo(row: &Value) -> Result<Record, String> {
    let text = string(row, "text")?;
    let values = placed_spans(row, text)?;
    Ok(Record { category: category_name(string(row, "domain")?), text: text.to_string(), values, unplaced: 0 })
}

fn first_words(description: &str) -> String {
    category_name(&description.split_whitespace().take(3).collect::<Vec<&str>>().join(" "))
}

fn egemma_secrets(row: &Value) -> Result<Record, String> {
    let text = string(row, "text")?;
    let values = placed_spans(row, text)?;
    Ok(Record { category: first_words(string(row, "theme")?), text: text.to_string(), values, unplaced: 0 })
}

fn egemma_lookalikes(row: &Value) -> Result<Record, String> {
    let text = string(row, "text")?;
    let placed_secret = |span: &Value| placed_as(&format!("secret_{}", string(span, "type")?), text, span);
    let values = members(row, "secrets")?.iter().map(placed_secret).collect::<Result<Vec<LabeledValue>, String>>()?;
    Ok(Record { category: first_words(string(row, "shape")?), text: text.to_string(), values, unplaced: 0 })
}

fn pii_trace(rows: &str) -> Result<Vec<Record>, String> {
    let mut messages = Vec::new();
    for line in rows.lines() {
        let conversation = json::parse(line).map_err(|error| format!("{error:?}"))?;
        let spans = members(&conversation, "spans")?;
        for turn in members(&conversation, "turns")? {
            for speaker in ["user", "assistant"] {
                let text = string(turn, speaker)?;
                let is_here = |span: &&Value| span.get("turn") == turn.get("turn") && span.get("source").and_then(Value::as_str) == Some(speaker);
                let values = spans.iter().filter(is_here).map(|span| placed(text, span)).collect::<Result<Vec<LabeledValue>, String>>()?;
                messages.push(Record { category: speaker.to_string(), text: text.to_string(), values, unplaced: 0 });
            }
        }
    }
    Ok(messages)
}

fn asq_phi(queries: &str) -> Result<Vec<Record>, String> {
    let mut records = Vec::new();
    for block in queries.split("===QUERY===\n").skip(1) {
        let (query, tags) = block.split_once("===PHI_TAGS===").ok_or("a query without tags")?;
        let mut record = Record { category: String::new(), text: query.trim().to_string(), values: Vec::new(), unplaced: 0 };
        for line in tags.lines().filter(|line| !line.trim().is_empty()) {
            let tag = json::parse(line).map_err(|error| format!("{error:?} in {line}"))?;
            place(&mut record, &string(&tag, "identifier_type")?.to_lowercase(), string(&tag, "value")?);
        }
        record.category = if record.values.is_empty() { "nothing-personal" } else { "personal" }.to_string();
        records.push(record);
    }
    Ok(records)
}

fn place(record: &mut Record, label: &str, value: &str) {
    let occurrences: Vec<usize> = record.text.match_indices(value).map(|(start, _)| start).collect();
    let whole: Vec<usize> = occurrences.iter().copied().filter(|start| stands_alone(&record.text, *start, *start + value.len())).collect();
    let chosen = if whole.is_empty() { occurrences } else { whole };
    if value.is_empty() || chosen.is_empty() {
        record.unplaced += 1;
        return;
    }
    record.values.extend(chosen.into_iter().map(|start| LabeledValue { label: label.to_string(), start, end: start + value.len() }));
}

fn stands_alone(text: &str, start: usize, end: usize) -> bool {
    let joins = |character: Option<char>| character.is_some_and(char::is_alphanumeric);
    !joins(text[..start].chars().next_back()) && !joins(text[end..].chars().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values_of(record: &Record) -> Vec<(&str, &str)> {
        record.values.iter().map(|value| (value.label.as_str(), &record.text[value.start..value.end])).collect()
    }

    #[test]
    fn privy_takes_its_labels_from_the_placeholders() {
        let row = r#"{"full_text":"{\"é\": \"a@example.com\", \"x\": \"qq\"}","masked":"{\"é\": \"{{email}}\", \"x\": \"{{string}}\"}","spans":[{"start_position":29,"end_position":31},{"start_position":7,"end_position":20}]}"#;
        let records = reader("privy").unwrap()(row).unwrap();
        assert_eq!(values_of(&records[0]), [("email", "a@example.com"), ("string", "qq")]);
        assert_eq!(records[0].category, "json");
    }

    #[test]
    fn nemotron_offsets_count_characters() {
        let row = r#"{"text":"Zoë: 57","domain":"Life & Health","spans":"[{'start': 0, 'end': 3, 'text': 'Zoë', 'label': 'first_name'}, {'start': 5, 'end': 7, 'text': 57, 'label': 'age'}]"}"#;
        let records = reader("nemotron").unwrap()(row).unwrap();
        assert_eq!(values_of(&records[0]), [("first_name", "Zoë"), ("age", "57")]);
        assert_eq!(records[0].category, "life-health");
    }

    #[test]
    fn gretel_values_are_labeled_wherever_they_stand_alone() {
        let row = r#"{"text":"Ann saw Annette. Ann left.","domain":"x","entities":"[{'entity': 'Ann', 'types': ['first_name']}, {'entity': 'Bob', 'types': ['first_name']}]"}"#;
        let records = reader("gretel").unwrap()(row).unwrap();
        assert_eq!(records[0].values.iter().map(|value| value.start).collect::<Vec<usize>>(), [0, 17]);
        assert_eq!(records[0].unplaced, 1);
    }

    #[test]
    fn pii_trace_messages_are_texts_of_their_own() {
        let row = r#"{"turns":[{"turn":0,"user":"é Ann","assistant":"Hi"}],"spans":[{"label":"private_person","turn":0,"source":"user","start":2,"end":5}]}"#;
        let records = reader("pii-trace").unwrap()(row).unwrap();
        assert_eq!(values_of(&records[0]), [("private_person", "Ann")]);
        assert_eq!((records.len(), records[1].text.as_str(), records[1].values.len()), (2, "Hi", 0));
    }

    #[test]
    fn egemma_secrets_come_with_their_type() {
        let row = r#"{"text":"é k9 a://u:p@h","shape":"some ids, and more","secrets":[{"type":"token","start":2,"end":4},{"type":"connection","start":5,"end":14}]}"#;
        let record = reader("egemma-lookalikes").unwrap()(row).unwrap().remove(0);
        assert_eq!(values_of(&record), [("secret_token", "k9"), ("login_in_url", "u:p")]);
        assert_eq!(record.category, "some-ids-and");
    }

    #[test]
    fn only_the_login_of_a_database_url_is_secret() {
        let row = r#"{"text":"at redis://:pw@4@db:1/","domain":"x","spans":[{"label":"DATABASE_URI","start":3,"end":22}]}"#;
        assert_eq!(values_of(&reader("tamarillo").unwrap()(row).unwrap()[0]), [("login_in_url", ":pw@4")]);
    }

    #[test]
    fn asq_phi_queries_without_tags_hold_nothing_personal() {
        let queries = "===QUERY===\nDose for Anna S.?\n===PHI_TAGS===\n{\"identifier_type\": \"NAME\", \"value\": \"Anna S.\"}\n\n===QUERY===\nDose at 34?\n===PHI_TAGS===\n\n";
        let records = reader("asq-phi").unwrap()(queries).unwrap();
        assert_eq!(values_of(&records[0]), [("name", "Anna S.")]);
        assert_eq!((records[1].text.as_str(), records[1].category.as_str()), ("Dose at 34?", "nothing-personal"));
    }
}

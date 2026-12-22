use std::collections::BTreeMap;

use json::Value;
use synth::{Kind, Patient};

pub fn random_run_id() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.subsec_nanos() ^ elapsed.as_secs() as u32);
    format!("{:08x}", nanos ^ std::process::id().rotate_left(16))
}

pub fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::write_string(&mut out, text);
    out
}

pub fn collect_strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            if let Ok(nested @ (Value::Object(_) | Value::Array(_))) = json::parse(text) {
                collect_strings(&nested, into);
            }
            into.push(text.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| collect_strings(item, into)),
        Value::Object(members) => members.iter().for_each(|(key, member)| {
            into.push(key.clone());
            collect_strings(member, into);
        }),
        Value::Number(number) => into.push(number.clone()),
        _ => {}
    }
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

pub fn contains_value(haystack: &str, value: &str) -> bool {
    let haystack = haystack.to_lowercase();
    let needle = value.to_lowercase();
    let bytes = haystack.as_bytes();
    let mut from = 0;
    while let Some(found) = haystack[from..].find(&needle) {
        let start = from + found;
        let end = start + needle.len();
        let bounded_before = start == 0 || !is_word_byte(bytes[start - 1]) || !is_word_byte(needle.as_bytes()[0]);
        let bounded_after = end == bytes.len() || !is_word_byte(bytes[end]) || !is_word_byte(needle.as_bytes()[needle.len() - 1]);
        if bounded_before && bounded_after {
            return true;
        }
        from = start + haystack[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

#[derive(Default)]
struct Tally {
    planted: usize,
    survived: usize,
}

pub struct Survivors {
    by_kind: BTreeMap<Kind, Tally>,
}

impl Survivors {
    pub fn count(patients: &[Patient], strings: &[String]) -> Survivors {
        let mut by_kind: BTreeMap<Kind, Tally> = BTreeMap::new();
        for (kind, value) in patients.iter().flat_map(Patient::planted_values) {
            let tally = by_kind.entry(kind).or_default();
            tally.planted += 1;
            if strings.iter().any(|text| contains_value(text, &value)) {
                tally.survived += 1;
            }
        }
        Survivors { by_kind }
    }

    pub fn any(&self) -> bool {
        self.by_kind.values().any(|tally| tally.survived > 0)
    }

    pub fn print(&self) {
        for (kind, tally) in &self.by_kind {
            let mark = if tally.survived == 0 { "  " } else { "✗ " };
            println!("  {mark}{:<24} {:>3} of {:>3}", kind.label(), tally.survived, tally.planted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_values_only_as_whole_words() {
        assert!(contains_value("call (202) 555-0142 today", "(202) 555-0142"));
        assert!(contains_value("Ada Okafor", "ada okafor"));
        assert!(!contains_value("[US_ZIP_CODE_123456]", "12345"));
        assert!(contains_value("zip=12345", "12345"));
    }

    #[test]
    fn counts_what_survived_even_inside_nested_json() {
        let patient = Patient::new(7, 0, 1);
        let mut strings = Vec::new();
        collect_strings(&Value::String(format!("{{\"a\":[{}]}}", quoted(&patient.email))), &mut strings);
        assert!(Survivors::count(&[patient], &strings).any());
        assert!(!Survivors::count(&[Patient::new(7, 0, 1)], &["nothing".to_string()]).any());
    }
}

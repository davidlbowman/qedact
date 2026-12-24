use std::collections::BTreeMap;
use std::time::Duration;

use cli::fail;
use http::{Client, Url};
use json::Value;
use synth::{Kind, Patient};

pub const EXIT_PASSED: i32 = 0;
pub const EXIT_LEAKED: i32 = 1;
pub const EXIT_FAILED: i32 = 2;

pub fn client_for(url: &str, timeout: Duration) -> Client {
    let parsed = Url::parse(url).unwrap_or_else(|error| fail(&format!("{url}: {error}")));
    Client::new(&parsed, timeout)
}

pub fn run_of(run_id: &str) -> (String, u32) {
    let run = run_id.to_lowercase();
    let run_number = synth::parse_run_id(&run).unwrap_or_else(|error| fail(&error));
    (run, run_number)
}

pub fn excerpt(body: &str, limit: usize) -> String {
    body.chars().take(limit).collect()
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

fn contains_value(haystack: &str, value: &str) -> bool {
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

fn any_contains(strings: &[String], value: &str) -> bool {
    strings.iter().any(|text| contains_value(text, value))
}

pub fn values_missing_from(strings: &[String], patient: &Patient) -> Vec<(Kind, String)> {
    patient.planted_values().into_iter().filter(|(_, value)| !any_contains(strings, value)).collect()
}

#[derive(Default)]
struct KindCount {
    planted: usize,
    leaked: usize,
}

#[derive(Default)]
pub struct LeakTally {
    by_kind: BTreeMap<Kind, KindCount>,
}

impl LeakTally {
    pub fn count(patients: &[Patient], strings: &[String]) -> LeakTally {
        let mut tally = LeakTally::default();
        for (kind, value) in patients.iter().flat_map(Patient::planted_values) {
            tally.add(kind, any_contains(strings, &value));
        }
        tally
    }

    pub fn add(&mut self, kind: Kind, leaked: bool) {
        let count = self.by_kind.entry(kind).or_default();
        count.planted += 1;
        count.leaked += usize::from(leaked);
    }

    pub fn any(&self) -> bool {
        self.by_kind.values().any(|count| count.leaked > 0)
    }

    pub fn print(&self) {
        for (kind, KindCount { planted, leaked }) in &self.by_kind {
            let mark = if *leaked == 0 { "  " } else { "✗ " };
            println!("  {mark}{:<24} {leaked:>3} of {planted:>3}", kind.label());
        }
    }
}

pub fn print_text_that_must_arrive_intact(texts: &[&str], arrived: impl Fn(&str) -> bool) {
    println!("\nText that isn't PHI, which should arrive intact:");
    for text in texts {
        let mark = if arrived(text) { "  kept     " } else { "  MISSING  " };
        println!("{mark}{text}");
    }
}

pub fn exit_with(verdict: &str, status: i32) -> ! {
    println!("\n{verdict}");
    std::process::exit(status)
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
    fn counts_what_leaked_even_inside_nested_json() {
        let patient = Patient::new(7, 0, 1);
        let mut strings = Vec::new();
        collect_strings(&Value::String(format!("{{\"a\":[{}]}}", json::quoted(&patient.email))), &mut strings);
        assert!(LeakTally::count(&[patient], &strings).any());
        assert!(!LeakTally::count(&[Patient::new(7, 0, 1)], &["nothing".to_string()]).any());
    }
}

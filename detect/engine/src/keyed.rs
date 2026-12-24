use patterns::KeyedValue;

use hits::Hit;
use crate::policy::Policy;

const KEYED_VALUE_SCORE: f64 = 0.85;
const KEYED_VALUE_DETECTOR: &str = "KeyedValueRecognizer";
const LONGEST_ABBREVIATED_KEY: usize = 3;
const PLACEHOLDERS: &[&str] = &[
    "empty", "false", "hidden", "masked", "n/a", "na", "nil", "none", "null", "redacted", "true", "undefined", "unknown",
];

pub fn key_of_field(field: &str) -> Option<&str> {
    let mut rest = field;
    while let Some(close) = rest.rfind(']') {
        let open = rest[..close].rfind('[')?;
        let key = &rest[open + 1..close];
        if !key.is_empty() {
            return Some(key);
        }
        rest = &rest[..open];
    }
    None
}

pub fn key_spellings(key: &str) -> Vec<String> {
    let key = key.trim_start_matches('@');
    let mut spellings = vec![snake_case(key)];
    let last = last_segment(key);
    if last.len() < key.len() {
        spellings.push(snake_case(last));
    }
    spellings
}

fn last_segment(key: &str) -> &str {
    key.rsplit_once('.').map_or(key, |(_, last)| last)
}

fn snake_case(key: &str) -> String {
    let mut snake = String::with_capacity(key.len() + 4);
    let mut previous_is_lower_or_digit = false;
    for character in key.chars() {
        if character.is_ascii_uppercase() && previous_is_lower_or_digit {
            snake.push('_');
        }
        previous_is_lower_or_digit = character.is_ascii_lowercase() || character.is_ascii_digit();
        snake.push(match character {
            '.' | '-' | ' ' => '_',
            other => other.to_ascii_lowercase(),
        });
    }
    snake
}

pub fn is_placeholder(value: &str) -> bool {
    let is_mask = value.chars().all(|character| matches!(character, '*' | 'x' | 'X' | '#' | '-' | '.' | '?'));
    is_mask || value.starts_with('<') || PLACEHOLDERS.iter().any(|placeholder| placeholder.eq_ignore_ascii_case(value))
}

fn is_abbreviated(key: &str) -> bool {
    snake_case(last_segment(key.trim_start_matches('@'))).len() <= LONGEST_ABBREVIATED_KEY
}

pub fn keyed_value_hits(text: &str, keyed_values: &[KeyedValue], policy: &Policy) -> Vec<Hit> {
    let mut hits = Vec::new();
    for keyed in keyed_values {
        let Some(entity) = policy.keyed_value_entity(keyed.key) else { continue };
        let value = text[keyed.start..keyed.end].trim();
        let ambiguous = !value.chars().any(|character| character.is_ascii_digit()) && is_abbreviated(keyed.key);
        if value.is_empty() || ambiguous || is_placeholder(value) || patterns::is_shared_account(value) {
            continue;
        }
        hits.push(Hit { start: keyed.start, end: keyed.end, entity: entity.to_string(), score: KEYED_VALUE_SCORE, detector: KEYED_VALUE_DETECTOR.to_string() });
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_keys_in_snake_case_and_by_their_last_segment() {
        assert_eq!(key_spellings("memberId"), vec!["member_id"]);
        assert_eq!(key_spellings("patient.first"), vec!["patient_first", "first"]);
        assert_eq!(key_spellings("@timestamp"), vec!["timestamp"]);
        assert_eq!(key_spellings("MRN"), vec!["mrn"]);
        assert_eq!(key_spellings("x-user-email"), vec!["x_user_email"]);
    }

    #[test]
    fn redacts_values_under_sensitive_keys_but_not_placeholders_or_shared_accounts() {
        let policy = Policy::parse("[detect.keyed_values]\nMEDICAL_RECORD_NUMBER = ['mrn']\nPERSON = ['user']\nUS_REFERRAL_NUMBER = ['ref']").unwrap();
        let text = r#"mrn=G47-41535 user=nnamdi_moyo mrn=null user=postgres "mrn":"<REDACTED>" other=1 ref=main ref=REF-1"#;
        let found: Vec<(&str, String)> =
            keyed_value_hits(text, &patterns::keyed_values(text), &policy).into_iter().map(|hit| (&text[hit.start..hit.end], hit.entity)).collect();
        assert_eq!(found, vec![
                ("G47-41535", "MEDICAL_RECORD_NUMBER".to_string()),
                ("nnamdi_moyo", "PERSON".to_string()),
                ("REF-1", "US_REFERRAL_NUMBER".to_string()),
            ]);
    }
}

use std::collections::HashSet;

use crate::detect::Hit;
use crate::log_templates::Token;
use crate::template::{is_hex_id, is_uuid};

pub const UNVERIFIED_ENTITY: &str = "UNVERIFIED_VALUE";
pub const STRICT_DETECTOR: &str = "StrictMode";
const STRICT_SCORE: f64 = 0.0;
const LONGEST_SAFE_INTEGER: usize = 4;
const SHORTEST_SAFE_HEX_HASH: usize = 16;
const PROTOCOL_WORDS: &[&str] = &[
    "critical", "debug", "delete", "err", "error", "false", "fatal", "get", "head", "http", "https", "info", "none", "notice", "null", "ok", "options", "patch",
    "post", "put", "trace", "true", "warn", "warning",
];
const STOP_WORDS_THAT_ARE_GIVEN_NAMES: &[&str] = &["will", "may"];
const SQL_KEYWORDS: &[&str] = &[
    "AND", "AS", "ASC", "BETWEEN", "BY", "COUNT", "DELETE", "DESC", "DISTINCT", "FROM", "GROUP", "HAVING", "IN", "INNER", "INSERT", "INTO", "IS", "JOIN",
    "LEFT", "LIKE", "LIMIT", "NOT", "NULL", "OFFSET", "ON", "OR", "ORDER", "RETURNING", "SELECT", "SET", "UPDATE", "VALUES", "WHERE",
];
const UNITS: &[&str] = &[
    "%", "b", "bytes", "cm", "d", "fr", "g", "gb", "gib", "h", "hz", "kb", "kg", "kib", "m", "mb", "mcg", "mg", "mib", "min", "ml", "mm", "ms", "ns", "px", "qps",
    "rps", "s", "sec", "tb", "us", "x", "µs",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrictShapes {
    pub allow_uuids: bool,
    pub allow_hex_ids: bool,
}

fn is_integer(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_small_integer(text: &str) -> bool {
    let unsigned = text.trim_start_matches(['+', '-']);
    is_integer(unsigned) && unsigned.len() <= LONGEST_SAFE_INTEGER
}

fn is_decimal(text: &str) -> bool {
    let unsigned = text.trim_start_matches(['+', '-']);
    matches!(unsigned.split_once('.'), Some((whole, fraction)) if is_integer(whole) && is_integer(fraction))
}

fn is_hex_hash(text: &str) -> bool {
    text.len() >= SHORTEST_SAFE_HEX_HASH && is_hex_id(text.as_bytes()) && text.bytes().any(|byte| byte.is_ascii_alphabetic())
}

fn is_measurement(text: &str) -> bool {
    let number_end = text.find(|character: char| !(character.is_ascii_digit() || character == '.')).unwrap_or(text.len());
    let (number, unit) = text.split_at(number_end);
    (is_integer(number) || is_decimal(number)) && UNITS.iter().any(|known| known.eq_ignore_ascii_case(unit))
}

pub struct SafeWords {
    lowercase_stop_words: HashSet<&'static str>,
}

impl SafeWords {
    pub fn new() -> SafeWords {
        SafeWords { lowercase_stop_words: patterns::stop_words().filter(|word| !STOP_WORDS_THAT_ARE_GIVEN_NAMES.contains(word)).collect() }
    }

    fn contains(&self, token: &str) -> bool {
        let is_lowercase_stop_word = self.lowercase_stop_words.contains(token);
        let is_sql_keyword = SQL_KEYWORDS.contains(&token);
        is_lowercase_stop_word || is_sql_keyword || PROTOCOL_WORDS.iter().any(|word| word.eq_ignore_ascii_case(token))
    }
}

pub fn is_safe_shape(token: &str, shapes: &StrictShapes, safe_words: &SafeWords) -> bool {
    let has_alphanumeric = token.chars().any(char::is_alphanumeric);
    !has_alphanumeric
        || safe_words.contains(token)
        || is_small_integer(token)
        || is_decimal(token)
        || is_measurement(token)
        || (shapes.allow_uuids && is_uuid(token))
        || (shapes.allow_hex_ids && is_hex_hash(token))
}

pub fn unverified_hits(text: &str, tokens: &[Token], verified: &[bool], safe_spans: &[(usize, usize)], shapes: &StrictShapes, safe_words: &SafeWords) -> Vec<Hit> {
    let lies_in_safe_span = |token: &Token| safe_spans.iter().any(|&(start, end)| start <= token.start && token.end <= end);
    tokens
        .iter()
        .zip(verified)
        .filter(|(token, is_verified)| !**is_verified && !lies_in_safe_span(token) && !is_safe_shape(&text[token.start..token.end], shapes, safe_words))
        .map(|(token, _)| Hit { start: token.start, end: token.end, entity: UNVERIFIED_ENTITY.to_string(), score: STRICT_SCORE, detector: STRICT_DETECTOR.to_string() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPES: StrictShapes = StrictShapes { allow_uuids: true, allow_hex_ids: true };

    #[test]
    fn counts_sizes_measurements_ids_and_protocol_words_are_safe_shapes() {
        let safe_words = SafeWords::new();
        let is_safe = |token: &str, shapes: &StrictShapes| is_safe_shape(token, shapes, &safe_words);
        for safe in ["200", "-3", "1961.59", "31ms", "4.5MB", "50%", "16Fr", "2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771", "9552ea04ebd96f12", "->", "INFO", "GET", "true"] {
            assert!(is_safe(safe, &SHAPES), "{safe}");
        }
        for unsafe_shape in ["H90303283", "29333037", "Okafor", "王伟", "10.0.0.1", "jdoe", "2025-01-05", "MR121160", "E1058347", "deadbeef"] {
            assert!(!is_safe(unsafe_shape, &SHAPES), "{unsafe_shape}");
        }
        let no_ids = StrictShapes { allow_uuids: false, allow_hex_ids: false };
        assert!(!is_safe("2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771", &no_ids));
        assert!(!is_safe("9552ea04ebd96f12", &no_ids));
    }

    #[test]
    fn lowercase_stop_words_and_upper_case_sql_keywords_are_safe_but_capitalized_names_are_not() {
        let safe_words = SafeWords::new();
        for safe in ["to", "with", "for", "SELECT", "FROM", "WHERE"] {
            assert!(is_safe_shape(safe, &SHAPES, &safe_words), "{safe}");
        }
        for name in ["Will", "will", "May", "may", "Select", "Ada"] {
            assert!(!is_safe_shape(name, &SHAPES, &safe_words), "{name}");
        }
    }
}

use hits::Hit;
use strict::{unverified_spans, IdShapes, Vocabulary};

pub const UNVERIFIED_ENTITY: &str = "UNVERIFIED_VALUE";
pub const STRICT_DETECTOR: &str = "StrictMode";
const STRICT_SCORE: f64 = 0.0;
const PROTOCOL_WORDS: &[&str] = &[
    "critical", "debug", "delete", "err", "error", "false", "fatal", "get", "head", "http", "https", "info", "none", "notice", "null", "ok", "options", "patch",
    "post", "put", "trace", "true", "warn", "warning",
];
const STOP_WORDS_THAT_ARE_GIVEN_NAMES: &[&str] = &["will", "may"];
const SQL_KEYWORDS: &[&str] = &[
    "ALLOW", "AND", "AS", "ASC", "BETWEEN", "BY", "CASE", "COUNT", "DELETE", "DESC", "DISTINCT", "ELSE", "END", "EXISTS", "FILTERING", "FROM", "GROUP", "HAVING",
    "IN", "INNER", "INSERT", "INTO", "IS", "JOIN", "LEFT", "LIKE", "LIMIT", "NOT", "NULL", "OFFSET", "ON", "OR", "ORDER", "RETURNING", "SELECT", "SET", "THEN",
    "UNION", "UPDATE", "USING", "VALUES", "WHEN", "WHERE",
];
const UNITS: &[&str] = &[
    "%", "b", "bytes", "cm", "d", "fr", "g", "gb", "gib", "h", "hz", "kb", "kg", "kib", "m", "mb", "mcg", "mg", "mib", "min", "ml", "mm", "ms", "ns", "px", "qps",
    "rps", "s", "sec", "tb", "us", "x", "µs",
];

pub fn is_sql_keyword(word: &str) -> bool {
    SQL_KEYWORDS.contains(&word)
}

pub struct UnverifiedTokens {
    vocabulary: Vocabulary,
}

impl UnverifiedTokens {
    pub fn new() -> UnverifiedTokens {
        let exact_words: Vec<&str> = patterns::stop_words()
            .filter(|word| !STOP_WORDS_THAT_ARE_GIVEN_NAMES.contains(word))
            .chain(SQL_KEYWORDS.iter().copied())
            .collect();
        UnverifiedTokens { vocabulary: Vocabulary::new(&exact_words, PROTOCOL_WORDS, UNITS) }
    }

    pub fn hits(&self, text: &str, verified: &[bool], safe_spans: &[(usize, usize)], shapes: IdShapes) -> Vec<Hit> {
        unverified_spans(text, verified, safe_spans, shapes, &self.vocabulary)
            .into_iter()
            .map(|(start, end)| Hit { start, end, entity: UNVERIFIED_ENTITY.to_string(), score: STRICT_SCORE, detector: STRICT_DETECTOR.to_string() })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPES: IdShapes = IdShapes { allow_uuids: true, allow_hex_ids: true };

    #[test]
    fn counts_sizes_measurements_ids_and_protocol_words_are_safe_shapes() {
        let unverified = UnverifiedTokens::new();
        let is_safe = |token: &str, shapes: IdShapes| unverified.hits(token, &[], &[], shapes).is_empty();
        for safe in ["200", "-3", "1961.59", "31ms", "4.5MB", "50%", "16Fr", "2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771", "9552ea04ebd96f12", "->", "INFO", "GET", "true"] {
            assert!(is_safe(safe, SHAPES), "{safe}");
        }
        for unsafe_shape in ["H90303283", "29333037", "Okafor", "王伟", "10.0.0.1", "jdoe", "2025-01-05", "MR121160", "E1058347", "deadbeef"] {
            assert!(!is_safe(unsafe_shape, SHAPES), "{unsafe_shape}");
        }
        let no_ids = IdShapes { allow_uuids: false, allow_hex_ids: false };
        assert!(!is_safe("2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771", no_ids));
        assert!(!is_safe("9552ea04ebd96f12", no_ids));
    }

    #[test]
    fn lowercase_stop_words_and_upper_case_sql_keywords_are_safe_but_capitalized_names_are_not() {
        let unverified = UnverifiedTokens::new();
        for safe in ["to", "with", "for", "SELECT", "FROM", "WHERE"] {
            assert!(unverified.hits(safe, &[], &[], SHAPES).is_empty(), "{safe}");
        }
        for name in ["Will", "will", "May", "may", "Select", "Ada"] {
            assert!(!unverified.hits(name, &[], &[], SHAPES).is_empty(), "{name}");
        }
    }
}

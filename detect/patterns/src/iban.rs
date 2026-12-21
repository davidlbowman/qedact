//! `IbanRecognizer`, which has its own `analyze`: each match is tried whole, then without its
//! last group, then without its last two, and the first that validates is kept.
//!
//! Validation is the mod-97 check digits, then the country's format (`iban_formats.txt`, from
//! Presidio's `iban_patterns.py`) matched at the start, case-sensitively. A lower-case IBAN with
//! good check digits fits only once upper-cased, and then keeps its score of 0.5 unvalidated.

use std::collections::HashMap;

use regex::Regex;

use crate::recognizer::{Pattern, Recognizer};
use crate::Hit;

pub const CONTEXT: &[&str] = &["iban", "bank", "transaction"];

pub struct Iban {
    recognizer: Recognizer,
    formats: HashMap<String, Regex>,
}

impl Iban {
    pub fn new() -> Iban {
        let pattern = Pattern::new(
            r"(?<![A-Z0-9])([A-Z]{2}[0-9]{2}(?:[ -]?[A-Z0-9]{4}){2,6})((?:[ -]?[A-Z0-9]{4})?)((?:[ -]?[A-Z0-9]{1,3})?)(?![A-Z0-9])",
            0.5,
            crate::recognizer::Needs::Digit,
        );
        let recognizer = Recognizer {
            name: "IbanRecognizer",
            entity: "IBAN_CODE",
            patterns: vec![pattern],
            context: CONTEXT,
            check: crate::recognizer::Check::None,
        };
        let mut formats = HashMap::new();
        for line in include_str!("iban_formats.txt").lines() {
            let Some((country, format)) = line.split_once(' ') else { continue };
            match Regex::new(&format!(r"\A(?:{})", format)) {
                Ok(r) => {
                    formats.insert(country.to_string(), r);
                }
                Err(e) => panic!("IBAN format {} refused: {:?}", country, e),
            }
        }
        Iban { recognizer, formats }
    }

    pub fn analyze(&self, text: &str, hits: &mut Vec<Hit>) {
        let pattern = &self.recognizer.patterns[0];
        for groups in pattern.regex.captures_all(text) {
            let Some((start, whole_end)) = groups[0] else { continue };
            for g in (1..groups.len()).rev() {
                let end = match groups[g] {
                    Some((_, e)) if e > 0 => e,
                    _ => whole_end,
                };
                if end == start {
                    continue;
                }
                let score = match self.validate(&text[start..end]) {
                    Some(true) => 1.0,
                    Some(false) => 0.0,
                    None => pattern.score,
                };
                if score > 0.0 {
                    hits.push(self.recognizer.hit(start, end, score));
                    break;
                }
            }
        }
    }

    /// `IbanRecognizer.validate_result`.
    fn validate(&self, text: &str) -> Option<bool> {
        let iban = crate::validate::without(text, &['-', ' ']);
        if iban.len() < 4 || !iban.is_char_boundary(4) || !check_digits_match(&iban) {
            return Some(false);
        }
        if self.fits(&iban) {
            Some(true)
        } else if self.fits(&iban.to_uppercase()) {
            None
        } else {
            Some(false)
        }
    }

    fn fits(&self, iban: &str) -> bool {
        let Some(country) = iban.get(..2) else { return false };
        match self.formats.get(country) {
            Some(format) => format.is_match(iban),
            None => false,
        }
    }
}

/// Whether the third and fourth characters are the check digits of the rest.
fn check_digits_match(iban: &str) -> bool {
    let upper = iban.to_uppercase();
    let moved = format!("{}{}00", &upper[4..], &upper[..2]);
    let mut remainder: u32 = 0;
    for c in moved.chars() {
        let value = match c {
            '0'..='9' => c as u32 - '0' as u32,
            'A'..='Z' => c as u32 - 'A' as u32 + 10,
            _ => return false,
        };
        remainder = if value >= 10 { (remainder * 100 + value) % 97 } else { (remainder * 10 + value) % 97 };
    }
    format!("{:02}", 98 - remainder) == iban[2..4]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(iban: &Iban, text: &str) -> Vec<(usize, usize, f64)> {
        let mut hits = Vec::new();
        iban.analyze(text, &mut hits);
        hits.iter().map(|h| (h.start, h.end, h.score)).collect()
    }

    #[test]
    fn validates_ibans() {
        let iban = Iban::new();
        assert_eq!(found(&iban, "pay DE89370400440532013000 now"), vec![(4, 26, 1.0)]);
        assert_eq!(found(&iban, "GB82 WEST 1234 5698 7654 32"), vec![(0, 27, 1.0)]);
        assert_eq!(found(&iban, "de89370400440532013000"), vec![(0, 22, 0.5)]);
        assert_eq!(found(&iban, "DE89370400440532013001"), vec![]);
        assert_eq!(found(&iban, "DE89 3704 0044 0532 0130 00 12"), vec![(0, 27, 1.0)]);
    }
}

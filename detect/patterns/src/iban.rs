use std::collections::HashMap;

use regex::Regex;

use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};
use crate::Hit;

pub const ENTITY: &str = "IBAN_CODE";
pub const CONTEXT_WORDS: &[&str] = &["iban", "bank", "transaction"];

pub struct IbanRecognizer {
    recognizer: Recognizer,
    format_by_country: HashMap<String, Regex>,
}

impl IbanRecognizer {
    pub fn new() -> IbanRecognizer {
        let pattern = Pattern::new(
            r"(?<![A-Z0-9])([A-Z]{2}[0-9]{2}(?:[ -]?[A-Z0-9]{4}){2,6})((?:[ -]?[A-Z0-9]{4})?)((?:[ -]?[A-Z0-9]{1,3})?)(?![A-Z0-9])",
            0.5,
            Prerequisite::AnyDigit,
        );
        let recognizer = Recognizer {
            name: "IbanRecognizer",
            entity: ENTITY,
            patterns: vec![pattern],
            context_words: CONTEXT_WORDS,
            check: Check::None,
        };
        let mut format_by_country = HashMap::new();
        for line in include_str!("iban_formats.txt").lines() {
            let Some((country, format)) = line.split_once(' ') else { continue };
            match Regex::new(&format!(r"\A(?:{format})")) {
                Ok(compiled) => {
                    format_by_country.insert(country.to_string(), compiled);
                }
                Err(error) => panic!("IBAN format {} refused: {:?}", country, error),
            }
        }
        IbanRecognizer { recognizer, format_by_country }
    }

    pub fn analyze(&self, text: &str, hits: &mut Vec<Hit>) {
        let pattern = &self.recognizer.patterns[0];
        for groups in pattern.regex.captures_all(text) {
            let Some((start, whole_end)) = groups[0] else { continue };
            for group in groups[1..].iter().rev() {
                let end = match group {
                    Some((_, group_end)) if *group_end > 0 => *group_end,
                    _ => whole_end,
                };
                if end == start {
                    continue;
                }
                let score = match self.validity(&text[start..end]) {
                    Validity::Valid => 1.0,
                    Validity::Invalid => 0.0,
                    Validity::ValidOnlyUppercased => pattern.score,
                };
                if score > 0.0 {
                    hits.push(self.recognizer.hit(start, end, score));
                    break;
                }
            }
        }
    }

    fn validity(&self, text: &str) -> Validity {
        let iban = text.replace(['-', ' '], "");
        if !checksums::iban_check_digits_match(iban.as_bytes()) {
            return Validity::Invalid;
        }
        if self.matches_country_format(&iban) {
            Validity::Valid
        } else if self.matches_country_format(&iban.to_uppercase()) {
            Validity::ValidOnlyUppercased
        } else {
            Validity::Invalid
        }
    }

    fn matches_country_format(&self, iban: &str) -> bool {
        let Some(country) = iban.get(..2) else { return false };
        match self.format_by_country.get(country) {
            Some(format) => format.is_match(iban),
            None => false,
        }
    }
}

enum Validity {
    Valid,
    ValidOnlyUppercased,
    Invalid,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(recognizer: &IbanRecognizer, text: &str) -> Vec<(usize, usize, f64)> {
        let mut hits = Vec::new();
        recognizer.analyze(text, &mut hits);
        hits.iter().map(|hit| (hit.start, hit.end, hit.score)).collect()
    }

    #[test]
    fn scores_ibans_by_check_digits_and_country_format() {
        let recognizer = IbanRecognizer::new();
        assert_eq!(found(&recognizer, "pay DE89370400440532013000 now"), vec![(4, 26, 1.0)]);
        assert_eq!(found(&recognizer, "GB82 WEST 1234 5698 7654 32"), vec![(0, 27, 1.0)]);
        assert_eq!(found(&recognizer, "de89370400440532013000"), vec![(0, 22, 0.5)]);
        assert_eq!(found(&recognizer, "DE89370400440532013001"), vec![]);
        assert_eq!(found(&recognizer, "DE89 3704 0044 0532 0130 00 12"), vec![(0, 27, 1.0)]);
    }
}

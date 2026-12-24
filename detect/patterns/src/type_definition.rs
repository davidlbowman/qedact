use regex::Flags;

use crate::iban::without_separators;
use crate::recognizer::{Check, Finder, Pattern, Prerequisite, Recognizer, PRESIDIO_FLAGS};
use crate::word_list::WordList;
use crate::{bitcoin, ip_address};

pub const POLICY_RECOGNIZER: &str = "policy.detect.types";
const DEFAULT_SCORE: f64 = 0.9;
const NPI_ISSUER_PREFIX: &str = "80840";

const CHECKSUMS: &[(&str, fn(&str) -> bool)] = &[
    ("bitcoin", |text| !bitcoin::is_valid_address(text)),
    ("dea", |text| !checksums::is_valid_dea_number(text.as_bytes())),
    ("iban", |text| !checksums::iban_check_digits_match(without_separators(text).as_bytes())),
    ("ip", ip_address::is_invalid),
    ("luhn", |text| fails_luhn("", text)),
    ("mac", |text| checksums::is_invalid_mac_address(text.as_bytes())),
    ("npi", |text| fails_luhn(NPI_ISSUER_PREFIX, text)),
    ("ssn", |text| checksums::is_invalid_ssn(text.as_bytes())),
    ("uuid", |text| checksums::is_invalid_uuid(text.as_bytes())),
];

fn fails_luhn(prefix: &str, text: &str) -> bool {
    let mut number = String::from(prefix);
    number.extend(text.chars().filter(char::is_ascii_digit));
    number.len() == prefix.len() || !checksums::passes_luhn(number.as_bytes())
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypePattern {
    pub regex: String,
    pub score: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypeDefinition {
    pub entity: String,
    pub replaces_built_in: bool,
    pub patterns: Vec<TypePattern>,
    pub words: Vec<String>,
    pub case_sensitive: bool,
    pub checksum: Option<String>,
    pub context_words: Vec<String>,
    pub score: Option<f64>,
}

impl TypeDefinition {
    fn check(&self) -> Result<Check, String> {
        let Some(name) = &self.checksum else { return Ok(Check::None) };
        match CHECKSUMS.iter().find(|(known, _)| known == name) {
            Some((_, is_invalid)) => Ok(Check::DropIfInvalid(*is_invalid)),
            None => {
                let known: Vec<&str> = CHECKSUMS.iter().map(|(known, _)| *known).collect();
                Err(format!("checksum {name:?} isn't one of {}", known.join(", ")))
            }
        }
    }

    fn compiled_patterns(&self) -> Result<Vec<Pattern>, String> {
        let flags = Flags { ignore_case: !self.case_sensitive, ..PRESIDIO_FLAGS };
        let compile = |pattern: &TypePattern| {
            let score = pattern.score.or(self.score).unwrap_or(DEFAULT_SCORE);
            Pattern::with_flags(&pattern.regex, flags, score, Prerequisite::Nothing)
                .map_err(|error| format!("pattern {:?}: {} at {}", pattern.regex, error.reason, error.at))
        };
        self.patterns.iter().map(compile).collect()
    }

    fn own_recognizers(&self) -> Result<Vec<Recognizer>, String> {
        let check = self.check()?;
        let mut finders = Vec::new();
        if !self.patterns.is_empty() {
            finders.push(Finder::Patterns { patterns: self.compiled_patterns()?, check });
        }
        if !self.words.is_empty() {
            finders.push(Finder::Words { words: WordList::new(&self.words, self.case_sensitive), score: self.score.unwrap_or(DEFAULT_SCORE) });
        }
        Ok(finders.into_iter().map(|finder| Recognizer::with_finder(POLICY_RECOGNIZER, &self.entity, &[], finder)).collect())
    }

    pub fn apply_to(&self, recognizers: &mut Vec<Recognizer>, context_words: &[String]) -> Result<(), String> {
        if self.replaces_built_in {
            recognizers.retain(|recognizer| recognizer.entity != self.entity);
        }
        let mut shared_words = context_words.to_vec();
        for recognizer in recognizers.iter_mut().filter(|recognizer| recognizer.entity == self.entity) {
            recognizer.fixed_score = self.score.or(recognizer.fixed_score);
            recognizer.context_words.extend_from_slice(context_words);
            shared_words.extend_from_slice(&recognizer.context_words);
        }
        for mut recognizer in self.own_recognizers()? {
            recognizer.context_words.clone_from(&shared_words);
            recognizers.push(recognizer);
        }
        Ok(())
    }
}

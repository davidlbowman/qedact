use regex::{Error, Flags, Regex};

use crate::iban::IbanFinder;
use crate::phone::PhoneFinder;
use crate::public_suffixes::PublicSuffixes;
use crate::secrets::LabelledSecretFinder;
use crate::text_facts::TextFacts;
use crate::word_list::WordList;

pub const PRESIDIO_FLAGS: Flags = Flags { ignore_case: true, multi_line: true, dot_all: true };

#[derive(Clone, Copy)]
pub enum Prerequisite {
    Nothing,
    AnyDigit,
    AnyByte(&'static [u8]),
    AnyWord(&'static [&'static str]),
}

impl Prerequisite {
    fn is_met_by(self, facts: &TextFacts) -> bool {
        match self {
            Prerequisite::Nothing => true,
            Prerequisite::AnyDigit => facts.has_digit,
            Prerequisite::AnyByte(bytes) => bytes.iter().any(|&byte| facts.has_byte(byte)),
            Prerequisite::AnyWord(words) => words.iter().any(|word| facts.contains_word(word)),
        }
    }
}

pub struct Pattern {
    pub regex: Regex,
    pub score: f64,
    pub prerequisite: Prerequisite,
}

impl Pattern {
    pub fn built_in(regex: &str, score: f64, prerequisite: Prerequisite) -> Pattern {
        Pattern::with_flags(regex, PRESIDIO_FLAGS, score, prerequisite).unwrap_or_else(|error| panic!("pattern {regex:?} refused: {error:?}"))
    }

    pub fn with_flags(regex: &str, flags: Flags, score: f64, prerequisite: Prerequisite) -> Result<Pattern, Error> {
        Ok(Pattern { regex: Regex::with_flags(regex, flags)?, score, prerequisite })
    }
}

#[derive(Clone, Copy)]
pub enum Check {
    None,
    ScoreOneIfValid(fn(&str) -> bool),
    DropIfInvalid(fn(&str) -> bool),
    ScoreOneIfRegisteredDomain,
}

impl Check {
    fn score(self, matched: &str, pattern_score: f64, public_suffixes: &PublicSuffixes) -> f64 {
        let score_if = |passes: bool| if passes { 1.0 } else { 0.0 };
        match self {
            Check::None => pattern_score,
            Check::ScoreOneIfValid(is_valid) => score_if(is_valid(matched)),
            Check::ScoreOneIfRegisteredDomain => score_if(public_suffixes.has_registered_domain(matched)),
            Check::DropIfInvalid(is_invalid) => {
                if is_invalid(matched) { 0.0 } else { pattern_score }
            }
        }
    }
}

pub struct Found {
    pub start: usize,
    pub end: usize,
    pub score: f64,
}

pub enum Finder {
    Patterns { patterns: Vec<Pattern>, check: Check },
    Words { words: WordList, score: f64 },
    Iban(IbanFinder),
    Phone(PhoneFinder),
    LabelledSecret(LabelledSecretFinder),
}

impl Finder {
    fn find(&self, text: &str, facts: &TextFacts, public_suffixes: &PublicSuffixes) -> Vec<Found> {
        match self {
            Finder::Patterns { patterns, check } => find_patterns(patterns, *check, text, facts, public_suffixes),
            Finder::Words { words, score } => words.find_all(text).into_iter().map(|(start, end)| Found { start, end, score: *score }).collect(),
            Finder::Iban(iban) if facts.has_digit => iban.find(text),
            Finder::Phone(phone) if facts.has_digit => phone.find(text),
            Finder::LabelledSecret(secret) => secret.find(text, facts),
            Finder::Iban(_) | Finder::Phone(_) => Vec::new(),
        }
    }
}

fn find_patterns(patterns: &[Pattern], check: Check, text: &str, facts: &TextFacts, public_suffixes: &PublicSuffixes) -> Vec<Found> {
    let mut found = Vec::new();
    for pattern in patterns.iter().filter(|pattern| pattern.prerequisite.is_met_by(facts)) {
        for (start, end) in pattern.regex.find_all(text) {
            if start < end {
                found.push(Found { start, end, score: check.score(&text[start..end], pattern.score, public_suffixes) });
            }
        }
    }
    remove_duplicates(found)
}

pub struct Recognizer {
    pub name: String,
    pub entity: String,
    pub context_words: Vec<String>,
    pub fixed_score: Option<f64>,
    finder: Finder,
}

impl Recognizer {
    pub fn new(name: &str, entity: &str, patterns: Vec<Pattern>, context_words: &[&str], check: Check) -> Recognizer {
        Recognizer::with_finder(name, entity, context_words, Finder::Patterns { patterns, check })
    }

    pub fn unchecked(name: &str, entity: &str, patterns: Vec<Pattern>, context_words: &[&str]) -> Recognizer {
        Recognizer::new(name, entity, patterns, context_words, Check::None)
    }

    pub fn with_finder(name: &str, entity: &str, context_words: &[&str], finder: Finder) -> Recognizer {
        Recognizer {
            name: name.to_string(),
            entity: entity.to_string(),
            context_words: context_words.iter().map(|word| word.to_lowercase()).collect(),
            fixed_score: None,
            finder,
        }
    }

    pub fn find(&self, text: &str, facts: &TextFacts, public_suffixes: &PublicSuffixes) -> Vec<Found> {
        let mut found = self.finder.find(text, facts, public_suffixes);
        if let Some(score) = self.fixed_score {
            found.iter_mut().for_each(|found| found.score = score);
        }
        found
    }
}

pub fn remove_duplicates(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by(|left, right| {
        left.start.cmp(&right.start).then((right.end - right.start).cmp(&(left.end - left.start))).then(right.score.total_cmp(&left.score))
    });
    let mut kept: Vec<Found> = Vec::new();
    let mut still_open: Vec<usize> = Vec::new();
    for candidate in found {
        if candidate.score <= 0.0 {
            continue;
        }
        still_open.retain(|&index| kept[index].end >= candidate.start);
        let contained_by_stronger = still_open.iter().any(|&index| candidate.end <= kept[index].end && candidate.score <= kept[index].score);
        if !contained_by_stronger {
            still_open.push(kept.len());
            kept.push(candidate);
        }
    }
    kept
}

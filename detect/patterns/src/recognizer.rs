use regex::{Flags, Regex};

use crate::public_suffixes::PublicSuffixes;
use crate::text_facts::TextFacts;
use crate::Hit;

pub const PRESIDIO_FLAGS: Flags = Flags { ignore_case: true, multi_line: true, dot_all: true };

#[derive(Clone, Copy)]
pub enum Prerequisite {
    AnyDigit,
    AnyByte(&'static [u8]),
    AnyWord(&'static [&'static str]),
}

impl Prerequisite {
    fn is_met_by(self, facts: &TextFacts) -> bool {
        match self {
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
    pub fn new(regex: &str, score: f64, prerequisite: Prerequisite) -> Pattern {
        match Regex::with_flags(regex, PRESIDIO_FLAGS) {
            Ok(compiled) => Pattern { regex: compiled, score, prerequisite },
            Err(error) => panic!("pattern {:?} refused: {:?}", regex, error),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Check {
    None,
    ScoreOneIfValid(fn(&str) -> bool),
    DropIfInvalid(fn(&str) -> bool),
    ScoreOneIfRegisteredDomain,
}

pub struct Recognizer {
    pub name: &'static str,
    pub entity: &'static str,
    pub patterns: Vec<Pattern>,
    pub context_words: &'static [&'static str],
    pub check: Check,
}

impl Recognizer {
    pub fn analyze(&self, text: &str, facts: &TextFacts, public_suffixes: &PublicSuffixes, hits: &mut Vec<Hit>) {
        let mut found = Vec::new();
        for pattern in &self.patterns {
            if !pattern.prerequisite.is_met_by(facts) {
                continue;
            }
            for (start, end) in pattern.regex.find_all(text) {
                if start == end {
                    continue;
                }
                let score = self.checked_score(&text[start..end], pattern.score, public_suffixes);
                if score > 0.0 {
                    found.push(self.hit(start, end, score));
                }
            }
        }
        hits.extend(remove_duplicates(found));
    }

    fn checked_score(&self, matched: &str, pattern_score: f64, public_suffixes: &PublicSuffixes) -> f64 {
        let score_if = |passes: bool| if passes { 1.0 } else { 0.0 };
        match self.check {
            Check::None => pattern_score,
            Check::ScoreOneIfValid(is_valid) => score_if(is_valid(matched)),
            Check::ScoreOneIfRegisteredDomain => score_if(public_suffixes.has_registered_domain(matched)),
            Check::DropIfInvalid(is_invalid) => {
                if is_invalid(matched) { 0.0 } else { pattern_score }
            }
        }
    }

    pub fn hit(&self, start: usize, end: usize, score: f64) -> Hit {
        Hit { start, end, entity: self.entity, score, recognizer: self.name }
    }
}

pub fn remove_duplicates(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by(|left, right| {
        left.entity
            .cmp(right.entity)
            .then(left.start.cmp(&right.start))
            .then((right.end - right.start).cmp(&(left.end - left.start)))
            .then(right.score.partial_cmp(&left.score).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut kept: Vec<Hit> = Vec::new();
    let mut still_open: Vec<usize> = Vec::new();
    for hit in hits {
        if hit.score <= 0.0 {
            continue;
        }
        still_open.retain(|&index| kept[index].entity == hit.entity && kept[index].end >= hit.start);
        let contained_by_stronger = still_open
            .iter()
            .any(|&index| hit.end <= kept[index].end && hit.score <= kept[index].score);
        if !contained_by_stronger {
            still_open.push(kept.len());
            kept.push(hit);
        }
    }
    kept
}

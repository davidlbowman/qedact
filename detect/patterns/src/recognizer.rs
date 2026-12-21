//! Presidio's `PatternRecognizer`: regexes with scores, a check on each match, and the removal of
//! matches that another of the recognizer's own matches contains.

use regex::{Flags, Regex};

use crate::domain::Suffixes;
use crate::text::Facts;
use crate::Hit;

/// Presidio's `global_regex_flags: 26`: IGNORECASE, MULTILINE and DOTALL.
pub const PRESIDIO_FLAGS: Flags = Flags { ignore_case: true, multi_line: true, dot_all: true };

/// What a text must hold before a regex is worth running on it. Each is implied by every match.
#[derive(Clone, Copy)]
pub enum Needs {
    Digit,
    /// One of these bytes.
    Byte(&'static [u8]),
    /// One of these words, in any case.
    Word(&'static [&'static str]),
}

impl Needs {
    fn met(self, facts: &Facts) -> bool {
        match self {
            Needs::Digit => facts.has_digit,
            Needs::Byte(bytes) => bytes.iter().any(|&b| facts.has_byte(b)),
            Needs::Word(words) => words.iter().any(|w| facts.contains_word(w)),
        }
    }
}

pub struct Pattern {
    pub regex: Regex,
    pub score: f64,
    pub needs: Needs,
}

impl Pattern {
    /// Compiles a pattern with Presidio's flags. The patterns are this crate's own, so a refusal
    /// is a bug in it.
    pub fn new(regex: &str, score: f64, needs: Needs) -> Pattern {
        match Regex::with_flags(regex, PRESIDIO_FLAGS) {
            Ok(regex) => Pattern { regex, score, needs },
            Err(e) => panic!("pattern {:?} refused: {:?}", regex, e),
        }
    }
}

/// A recognizer's own test of a match: Presidio's `validate_result`, which makes the score 1.0 or
/// drops the match, or its `invalidate_result`, which drops it or leaves it.
#[derive(Clone, Copy)]
pub enum Check {
    None,
    Validate(fn(&str) -> bool),
    Invalidate(fn(&str) -> bool),
    /// Validates that an email's domain is registered under a public suffix.
    Domain,
}

pub struct Recognizer {
    pub name: &'static str,
    pub entity: &'static str,
    pub patterns: Vec<Pattern>,
    pub context: &'static [&'static str],
    pub check: Check,
}

impl Recognizer {
    /// Presidio's `PatternRecognizer.analyze`.
    pub fn analyze(&self, text: &str, facts: &Facts, suffixes: &Suffixes, hits: &mut Vec<Hit>) {
        let mut found = Vec::new();
        for pattern in &self.patterns {
            if !pattern.needs.met(facts) {
                continue;
            }
            for (start, end) in pattern.regex.find_all(text) {
                if start == end {
                    continue;
                }
                let matched = &text[start..end];
                let mut score = pattern.score;
                match self.check {
                    Check::None => {}
                    Check::Validate(valid) => score = if valid(matched) { 1.0 } else { 0.0 },
                    Check::Domain => score = if suffixes.has_registered_domain(matched) { 1.0 } else { 0.0 },
                    Check::Invalidate(invalid) => {
                        if invalid(matched) {
                            score = 0.0;
                        }
                    }
                }
                if score > 0.0 {
                    found.push(self.hit(start, end, score));
                }
            }
        }
        hits.extend(remove_duplicates(found));
    }

    pub fn hit(&self, start: usize, end: usize, score: f64) -> Hit {
        Hit { start, end, entity: self.entity, score, recognizer: self.name }
    }
}

/// Presidio's `EntityRecognizer.remove_duplicates`: drops exact duplicates, and any hit that
/// another of the same entity contains with a score at least as high.
pub fn remove_duplicates(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by(|a, b| {
        a.entity
            .cmp(b.entity)
            .then(a.start.cmp(&b.start))
            .then((b.end - b.start).cmp(&(a.end - a.start)))
            .then(b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut kept: Vec<Hit> = Vec::new();
    // The kept hits of the current entity that reach the current start: only they can contain it.
    let mut active: Vec<usize> = Vec::new();
    for hit in hits {
        if hit.score <= 0.0 {
            continue;
        }
        active.retain(|&k| kept[k].entity == hit.entity && kept[k].end >= hit.start);
        let contained = active.iter().any(|&k| hit.end <= kept[k].end && hit.score <= kept[k].score);
        if !contained {
            active.push(kept.len());
            kept.push(hit);
        }
    }
    kept
}

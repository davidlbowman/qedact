//! The gate in front of the name models: a text whose words are all known template words skips
//! them. The vocabulary is learned from traffic, from the texts the models do read.
//!
//! A *word* is what could be a name: a token of letters, or in a token that mixes letters and
//! digits, such as `jsmith42`, a run of three or more letters with a lowercase one among them.
//! Ids such as `FDS9N2CPNS9` or `E25E0D`, and the runs that templates vary, aren't words. Words
//! are told apart by case, so `Brown` and `brown` are two.
//!
//! A word becomes *known* once the models have read it in `known_after` texts, each a different
//! template, and never found it inside a name, place, date or other entity that the policy
//! doesn't ignore. A word they find inside one even once is never known. So a name that traffic
//! carries often stays unknown, since the models find it, and texts with it keep going to them.
//!
//! The vocabulary holds at most `capacity` words, and forgets the least recently used half when
//! full.
//!
//! It is off by default: on the eval's dev set it let one more medical record number through,
//! and on the load test's traffic templates had already spared the models every text it would.

use std::collections::HashMap;

use crate::template;

struct Word {
    /// The texts the models read it in.
    texts: u32,
    /// Whether the models ever found it inside an entity.
    flagged: bool,
    stamp: u64,
}

pub struct Vocabulary {
    capacity: usize,
    clock: u64,
    words: HashMap<String, Word>,
}

/// The words of a text, as byte ranges, in order.
pub fn words(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let runs = template::runs(text);
    let mut out = Vec::new();
    let mut r = 0;
    for (start, end) in template::tokens(text) {
        while r < runs.len() && runs[r].1 <= start {
            r += 1;
        }
        // A token inside a UUID or hex id is part of an id.
        if r < runs.len() && runs[r].0 <= start && end <= runs[r].1 {
            continue;
        }
        let token = &text[start..end];
        if !token.bytes().any(|b| b.is_ascii_digit()) {
            out.push((start, end));
            continue;
        }
        // Letters among digits: each run of them that could be a name.
        let mut i = start;
        while i < end {
            if bytes[i].is_ascii_digit() {
                i += 1;
                continue;
            }
            let from = i;
            while i < end && !bytes[i].is_ascii_digit() {
                i += 1;
            }
            let part = &text[from..i];
            if part.chars().count() >= 3 && part.chars().any(|c| c.is_lowercase()) {
                out.push((from, i));
            }
        }
    }
    out
}

impl Vocabulary {
    pub fn new(capacity: usize) -> Vocabulary {
        Vocabulary { capacity, clock: 0, words: HashMap::new() }
    }

    /// Whether every word of the text is known, after `known_after` texts. A text with no words
    /// at all passes too.
    pub fn knows(&mut self, text: &str, known_after: usize) -> bool {
        if known_after == 0 || self.capacity == 0 {
            return false;
        }
        self.clock += 1;
        let clock = self.clock;
        for (s, e) in words(text) {
            match self.words.get_mut(&text[s..e]) {
                Some(w) if !w.flagged && w.texts as usize >= known_after => w.stamp = clock,
                _ => return false,
            }
        }
        true
    }

    /// Learns from a text the models read, and the byte ranges of the entities they found in it.
    pub fn learn(&mut self, text: &str, entities: &[(usize, usize)]) {
        if self.capacity == 0 {
            return;
        }
        let found = words(text);
        if found.is_empty() {
            return;
        }
        if self.words.len() + found.len() > self.capacity {
            let mut stamps: Vec<u64> = self.words.values().map(|w| w.stamp).collect();
            stamps.sort();
            let cut = stamps[stamps.len() / 2];
            self.words.retain(|_, w| w.stamp > cut);
        }
        self.clock += 1;
        let clock = self.clock;
        let mut counted: Vec<&str> = Vec::with_capacity(found.len());
        for (s, e) in found {
            let word = &text[s..e];
            let flagged = entities.iter().any(|&(a, b)| a < e && s < b);
            let first = !counted.contains(&word);
            let w = match self.words.get_mut(word) {
                Some(w) => w,
                None => {
                    self.words.insert(word.to_string(), Word { texts: 0, flagged: false, stamp: clock });
                    self.words.get_mut(word).unwrap()
                }
            };
            if first {
                w.texts = w.texts.saturating_add(1);
                counted.push(word);
            }
            w.flagged |= flagged;
            w.stamp = clock;
        }
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|(s, e)| &text[s..e]).collect()
    }

    #[test]
    fn words_are_what_could_be_names() {
        assert_eq!(of("user jsmith42 got FDS9N2CPNS9 and E25E0D at 7f3a9c0e21"), vec!["user", "jsmith", "got", "and", "at"]);
        assert_eq!(of("id 2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771 for Zoë"), vec!["id", "for", "Zoë"]);
        assert_eq!(of("12:30 -> 99"), Vec::<&str>::new());
    }

    #[test]
    fn words_become_known_unless_flagged() {
        let mut v = Vocabulary::new(100);
        for i in 0..3 {
            let text = format!("slot booked for Ada{}", " ".repeat(i));
            v.learn(&text, &[(16, 19)]);
        }
        assert!(v.knows("slot booked", 3));
        assert!(!v.knows("slot booked", 4));
        v.learn("slot booked", &[]);
        assert!(!v.knows("slot booked", 5));
        assert!(v.knows("slot booked", 4));
        assert!(!v.knows("slot booked for Ada", 4));
        assert!(!v.knows("Slot booked", 4));
        assert!(v.knows("12", 4));
        assert!(!v.knows("slot booked", 0));
    }

    #[test]
    fn a_full_vocabulary_forgets() {
        let mut v = Vocabulary::new(4);
        v.learn("a b c", &[]);
        v.learn("d e f", &[]);
        assert!(v.len() <= 4);
    }
}

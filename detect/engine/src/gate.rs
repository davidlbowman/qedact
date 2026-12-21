use std::collections::HashMap;

use crate::recency::forget_least_recent_half;
use crate::template;

const SHORTEST_WORD_AMONG_DIGITS: usize = 3;

struct WordRecord {
    texts_read_in: u32,
    ever_inside_entity: bool,
    last_used: u64,
}

pub struct Vocabulary {
    capacity: usize,
    clock: u64,
    words: HashMap<String, WordRecord>,
}

fn could_be_name_among_digits(part: &str) -> bool {
    part.chars().count() >= SHORTEST_WORD_AMONG_DIGITS && part.chars().any(char::is_lowercase)
}

fn letter_runs_among_digits(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut i = start;
    while i < end {
        if bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let run_start = i;
        while i < end && !bytes[i].is_ascii_digit() {
            i += 1;
        }
        if could_be_name_among_digits(&text[run_start..i]) {
            runs.push((run_start, i));
        }
    }
    runs
}

pub fn words(text: &str) -> Vec<(usize, usize)> {
    let slots = template::slots(text);
    let mut words = Vec::new();
    let mut slot = 0;
    for (start, end) in template::alphanumeric_tokens(text) {
        while slot < slots.len() && slots[slot].1 <= start {
            slot += 1;
        }
        let inside_slot = slot < slots.len() && slots[slot].0 <= start && end <= slots[slot].1;
        if inside_slot {
            continue;
        }
        if text[start..end].bytes().any(|byte| byte.is_ascii_digit()) {
            words.extend(letter_runs_among_digits(text, start, end));
        } else {
            words.push((start, end));
        }
    }
    words
}

impl Vocabulary {
    pub fn new(capacity: usize) -> Vocabulary {
        Vocabulary { capacity, clock: 0, words: HashMap::new() }
    }

    pub fn knows_every_word(&mut self, text: &str, known_after: usize) -> bool {
        if known_after == 0 || self.capacity == 0 {
            return false;
        }
        self.clock += 1;
        let clock = self.clock;
        for (start, end) in words(text) {
            match self.words.get_mut(&text[start..end]) {
                Some(record) if !record.ever_inside_entity && record.texts_read_in as usize >= known_after => record.last_used = clock,
                _ => return false,
            }
        }
        true
    }

    pub fn learn(&mut self, text: &str, entities: &[(usize, usize)]) {
        if self.capacity == 0 {
            return;
        }
        let found = words(text);
        if found.is_empty() {
            return;
        }
        if self.words.len() + found.len() > self.capacity {
            forget_least_recent_half(&mut self.words, |record| record.last_used);
        }
        self.clock += 1;
        let clock = self.clock;
        let mut counted: Vec<&str> = Vec::with_capacity(found.len());
        for (start, end) in found {
            let word = &text[start..end];
            let inside_entity = entities.iter().any(|&(entity_start, entity_end)| entity_start < end && start < entity_end);
            let record = self.words.entry(word.to_string()).or_insert(WordRecord { texts_read_in: 0, ever_inside_entity: false, last_used: clock });
            if !counted.contains(&word) {
                record.texts_read_in = record.texts_read_in.saturating_add(1);
                counted.push(word);
            }
            record.ever_inside_entity |= inside_entity;
            record.last_used = clock;
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.words.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words_of(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|(start, end)| &text[start..end]).collect()
    }

    #[test]
    fn words_are_what_could_be_names() {
        assert_eq!(words_of("user jsmith42 got FDS9N2CPNS9 and E25E0D at 7f3a9c0e21"), vec!["user", "jsmith", "got", "and", "at"]);
        assert_eq!(words_of("id 2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771 for Zoë"), vec!["id", "for", "Zoë"]);
        assert_eq!(words_of("12:30 -> 99"), Vec::<&str>::new());
    }

    #[test]
    fn words_become_known_unless_ever_inside_an_entity() {
        let mut vocabulary = Vocabulary::new(100);
        for i in 0..3 {
            let text = format!("slot booked for Ada{}", " ".repeat(i));
            vocabulary.learn(&text, &[(16, 19)]);
        }
        assert!(vocabulary.knows_every_word("slot booked", 3));
        assert!(!vocabulary.knows_every_word("slot booked", 4));
        vocabulary.learn("slot booked", &[]);
        assert!(!vocabulary.knows_every_word("slot booked", 5));
        assert!(vocabulary.knows_every_word("slot booked", 4));
        assert!(!vocabulary.knows_every_word("slot booked for Ada", 4));
        assert!(!vocabulary.knows_every_word("Slot booked", 4));
        assert!(vocabulary.knows_every_word("12", 4));
        assert!(!vocabulary.knows_every_word("slot booked", 0));
    }

    #[test]
    fn a_full_vocabulary_forgets() {
        let mut vocabulary = Vocabulary::new(4);
        vocabulary.learn("a b c", &[]);
        vocabulary.learn("d e f", &[]);
        assert!(vocabulary.len() <= 4);
    }
}

use std::collections::HashMap;

use regex::Span;

const ROOT: u32 = 0;

pub struct WordList {
    next_node: HashMap<(u32, char), u32>,
    ends_a_word: Vec<bool>,
    case_sensitive: bool,
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn is_boundary(before: Option<char>, after: Option<char>) -> bool {
    !(before.is_some_and(is_word_character) && after.is_some_and(is_word_character))
}

impl WordList {
    pub fn new(words: &[String], case_sensitive: bool) -> WordList {
        let mut list = WordList { next_node: HashMap::new(), ends_a_word: vec![false], case_sensitive };
        for word in words {
            let mut node = ROOT;
            for character in word.split_whitespace().collect::<Vec<&str>>().join(" ").chars() {
                for folded in list.folded(character) {
                    node = list.add_node(node, folded);
                }
            }
            list.ends_a_word[node as usize] = true;
        }
        list.ends_a_word[ROOT as usize] = false;
        list
    }

    fn folded(&self, character: char) -> Vec<char> {
        if self.case_sensitive || character.is_ascii_digit() { vec![character] } else { character.to_lowercase().collect() }
    }

    fn add_node(&mut self, from: u32, character: char) -> u32 {
        let new_node = self.ends_a_word.len() as u32;
        let node = *self.next_node.entry((from, character)).or_insert(new_node);
        if node == new_node {
            self.ends_a_word.push(false);
        }
        node
    }

    fn step(&self, mut node: u32, character: char) -> Option<u32> {
        if character.is_ascii() {
            let folded = if self.case_sensitive { character } else { character.to_ascii_lowercase() };
            return self.next_node.get(&(node, folded)).copied();
        }
        for folded in self.folded(character) {
            node = *self.next_node.get(&(node, folded))?;
        }
        Some(node)
    }

    pub fn find_all(&self, text: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut previous = None;
        let mut covered_until = 0;
        for (start, character) in text.char_indices() {
            if start >= covered_until && is_boundary(previous, Some(character)) {
                if let Some(end) = self.longest_word_at(text, start) {
                    spans.push((start, end));
                    covered_until = end;
                }
            }
            previous = Some(character);
        }
        spans
    }

    fn longest_word_at(&self, text: &str, start: usize) -> Option<usize> {
        let mut node = ROOT;
        let mut longest = None;
        let mut characters = text[start..].char_indices().peekable();
        while let Some((offset, character)) = characters.next() {
            let next = if character.is_whitespace() { self.step(node, ' ') } else { self.step(node, character) };
            let Some(next) = next else { break };
            node = next;
            while character.is_whitespace() && characters.peek().is_some_and(|(_, following)| following.is_whitespace()) {
                characters.next();
            }
            let following = characters.peek().map(|&(_, following)| following);
            if self.ends_a_word[node as usize] && is_boundary(Some(character), following) {
                longest = Some(start + offset + character.len_utf8());
            }
        }
        longest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'text>(words: &[&str], case_sensitive: bool, text: &'text str) -> Vec<&'text str> {
        let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
        WordList::new(&words, case_sensitive).find_all(text).into_iter().map(|(start, end)| &text[start..end]).collect()
    }

    #[test]
    fn finds_whole_words_and_the_longest_phrase_in_any_case_and_spacing() {
        let words = ["Project Heron", "heron", "Project Heron East", "C++", "Élan"];
        assert_eq!(found(&words, false, "project  heron east shipped; HERON, herons, blueheron"), vec!["project  heron east", "HERON"]);
        assert_eq!(found(&words, false, "about project\nheron eastward"), vec!["project\nheron"]);
        assert_eq!(found(&words, false, "wrote c++ for élan"), vec!["c++", "élan"]);
        assert_eq!(found(&["Heron"], true, "heron Heron HERON"), vec!["Heron"]);
        assert!(found(&["", "  "], false, "any text").is_empty() && found(&[], false, "any").is_empty());
    }
}

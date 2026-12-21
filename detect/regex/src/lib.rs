mod ast;
mod class;
mod compile;
mod dfa;
mod look;
mod parse;
mod simplify;
mod vm;

pub use class::is_space;
pub use parse::Flags;

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use compile::Compiled;
use vm::{Cache, Search, UNSET};

pub type Span = (usize, usize);
pub type Groups = Vec<Option<Span>>;

#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub at: usize,
    pub reason: String,
}

pub struct Regex {
    compiled: Compiled,
    capture_count: usize,
    dfa_cache_key: usize,
}

static NEXT_DFA_CACHE_KEY: AtomicUsize = AtomicUsize::new(0);

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        Regex::with_flags(pattern, Flags::default())
    }

    pub fn with_flags(pattern: &str, flags: Flags) -> Result<Regex, Error> {
        let (node, capture_count) = parse::parse(pattern, flags)?;
        let compiled = compile::compile(&simplify::simplify(node))?;
        Ok(Regex { compiled, capture_count, dfa_cache_key: NEXT_DFA_CACHE_KEY.fetch_add(1, Ordering::Relaxed) })
    }

    pub fn is_match(&self, text: &str) -> bool {
        with_thread_cache(|cache| self.search(text, 0, None, true, true, cache, &mut [UNSET; 2]))
    }

    pub fn is_full_match(&self, text: &str) -> bool {
        with_thread_cache(|cache| vm::search(&self.compiled, text, &Search::whole_text(2, true), cache, &mut [UNSET; 2]))
    }

    pub fn find_at(&self, text: &str, start: usize) -> Option<Span> {
        let start = next_char_boundary(text, start)?;
        let mut found = [UNSET; 2];
        let matched = with_thread_cache(|cache| self.search(text, start, None, true, false, cache, &mut found));
        if matched { Some((found[0], found[1])) } else { None }
    }

    pub fn captures_at(&self, text: &str, start: usize) -> Option<Groups> {
        let start = next_char_boundary(text, start)?;
        let mut slots = self.unset_slots();
        let matched = with_thread_cache(|cache| self.search(text, start, None, true, false, cache, &mut slots));
        if matched { Some(self.groups(&slots)) } else { None }
    }

    pub fn captures_prefix(&self, text: &str) -> Option<Groups> {
        let mut slots = self.unset_slots();
        let search = Search::prefix(slots.len());
        let matched = with_thread_cache(|cache| vm::search(&self.compiled, text, &search, cache, &mut slots));
        if matched { Some(self.groups(&slots)) } else { None }
    }

    pub fn find_all(&self, text: &str) -> Vec<Span> {
        with_thread_cache(|cache| self.successive_matches(text, 2, cache))
            .into_iter()
            .map(|slots| (slots[0], slots[1]))
            .collect()
    }

    pub fn captures_all(&self, text: &str) -> Vec<Groups> {
        let slot_count = self.unset_slots().len();
        with_thread_cache(|cache| self.successive_matches(text, slot_count, cache))
            .iter()
            .map(|slots| self.groups(slots))
            .collect()
    }

    fn unset_slots(&self) -> Vec<usize> {
        vec![UNSET; 2 * (self.capture_count + 1)]
    }

    fn groups(&self, slots: &[usize]) -> Groups {
        (0..=self.capture_count)
            .map(|group| {
                let (start, end) = (slots[2 * group], slots[2 * group + 1]);
                if start == UNSET || end == UNSET { None } else { Some((start, end)) }
            })
            .collect()
    }

    fn successive_matches(&self, text: &str, slot_count: usize, cache: &mut Cache) -> Vec<Vec<usize>> {
        let mut matches = Vec::new();
        let mut start = 0;
        let mut forbid_empty_match_at = None;
        let mut text_is_new_to_cache = true;
        let mut slots = vec![UNSET; slot_count];
        while start <= text.len() && self.search(text, start, forbid_empty_match_at, text_is_new_to_cache, false, cache, &mut slots) {
            text_is_new_to_cache = false;
            let (match_start, match_end) = (slots[0], slots[1]);
            matches.push(slots.clone());
            forbid_empty_match_at = if match_start == match_end { Some(match_end) } else { None };
            start = match_end;
        }
        matches
    }

    fn search(
        &self,
        text: &str,
        start: usize,
        forbid_empty_match_at: Option<usize>,
        text_is_new_to_cache: bool,
        any_match_will_do: bool,
        cache: &mut Cache,
        found: &mut [usize],
    ) -> bool {
        let program = &self.compiled.main;
        let mut from = start;
        let mut text_is_new_to_cache = text_is_new_to_cache;
        loop {
            let dfa = cache.dfas_by_regex.entry(self.dfa_cache_key).or_insert_with(|| dfa::Dfa::new(program));
            let (pike_start, last_start) = match dfa {
                None => (from, usize::MAX),
                Some(machine) => match machine.find(program, text.as_bytes(), from) {
                    Some(dfa::Found::Nothing) => return false,
                    Some(dfa::Found::Candidate { .. }) if any_match_will_do && machine.exact => return true,
                    Some(dfa::Found::Candidate { earliest_start, first_end }) => {
                        if machine.exact { (earliest_start, usize::MAX) } else { (earliest_start, first_end) }
                    }
                    None => {
                        *dfa = None;
                        (from, usize::MAX)
                    }
                },
            };
            let search = Search {
                start: pike_start,
                anchored: false,
                must_reach_text_end: false,
                forbid_empty_match_at,
                any_match_will_do,
                slot_count: found.len(),
                text_is_new_to_cache,
                last_start,
            };
            if vm::search(&self.compiled, text, &search, cache, found) {
                return true;
            }
            text_is_new_to_cache = false;
            if last_start == usize::MAX {
                return false;
            }
            match next_char_boundary(text, last_start + 1) {
                Some(next) => from = next,
                None => return false,
            }
        }
    }
}

thread_local! {
    static THREAD_CACHE: RefCell<Cache> = RefCell::new(Cache::new());
}

fn with_thread_cache<T>(search: impl FnOnce(&mut Cache) -> T) -> T {
    THREAD_CACHE.with(|cache| search(&mut cache.borrow_mut()))
}

fn next_char_boundary(text: &str, mut at: usize) -> Option<usize> {
    while at <= text.len() {
        if text.is_char_boundary(at) {
            return Some(at);
        }
        at += 1;
    }
    None
}

pub struct RegexSet {
    compiled: Compiled,
}

impl RegexSet {
    pub fn new(patterns: &[&str]) -> Result<RegexSet, Error> {
        let mut branches = Vec::new();
        for (index, pattern) in patterns.iter().enumerate() {
            let (node, _) = parse::parse(pattern, Flags::default())
                .map_err(|error| Error { at: error.at, reason: format!("pattern {}: {}", index, error.reason) })?;
            branches.push(simplify::simplify(node));
        }
        let matches_nothing = ast::Node::Class(class::Class::new(Vec::new(), Vec::new(), false, false));
        let node = if branches.is_empty() { matches_nothing } else { ast::Node::Alternation(branches) };
        Ok(RegexSet { compiled: compile::compile(&node)? })
    }

    pub fn is_full_match_any(&self, text: &str) -> bool {
        with_thread_cache(|cache| vm::search(&self.compiled, text, &Search::whole_text(2, true), cache, &mut [UNSET; 2]))
    }
}

#[cfg(test)]
mod tests;

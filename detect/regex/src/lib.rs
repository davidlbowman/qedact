mod ast;
mod class;
mod compile;
mod parse;
mod simplify;

pub use matcher::is_space;
pub use parse::Flags;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

use matcher::{next_char_boundary, Cache, Compiled, Dfa, FindOptions, Search, UNSET};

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
    identity: Arc<usize>,
}

static NEXT_IDENTITY: AtomicUsize = AtomicUsize::new(0);

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        Regex::with_flags(pattern, Flags::default())
    }

    pub fn built_in(pattern: &str) -> Regex {
        Regex::built_in_with_flags(pattern, Flags::default())
    }

    pub fn built_in_with_flags(pattern: &str, flags: Flags) -> Regex {
        Regex::with_flags(pattern, flags).unwrap_or_else(|error| panic!("built-in pattern {pattern:?} refused: {error:?}"))
    }

    pub fn with_flags(pattern: &str, flags: Flags) -> Result<Regex, Error> {
        let (node, capture_count) = parse::parse(pattern, flags)?;
        let compiled = compile::compile(&simplify::simplify(node))?;
        Ok(Regex { compiled, capture_count, identity: Arc::new(NEXT_IDENTITY.fetch_add(1, Ordering::Relaxed)) })
    }

    pub fn is_match(&self, text: &str) -> bool {
        with_thread_cache(|cache| self.find(text, 0, true, cache, &mut [UNSET; 2]))
    }

    pub fn is_full_match(&self, text: &str) -> bool {
        matches_whole_text(&self.compiled, text)
    }

    pub fn find_at(&self, text: &str, start: usize) -> Option<Span> {
        let start = next_char_boundary(text.as_bytes(), start)?;
        let mut found = [UNSET; 2];
        let matched = with_thread_cache(|cache| self.find(text, start, false, cache, &mut found));
        if matched { Some((found[0], found[1])) } else { None }
    }

    pub fn captures_at(&self, text: &str, start: usize) -> Option<Groups> {
        let start = next_char_boundary(text.as_bytes(), start)?;
        let mut slots = self.unset_slots();
        let matched = with_thread_cache(|cache| self.find(text, start, false, cache, &mut slots));
        if matched { Some(self.groups(&slots)) } else { None }
    }

    pub fn captures_prefix(&self, text: &str) -> Option<Groups> {
        let mut slots = self.unset_slots();
        let matched =
            with_thread_cache(|cache| matcher::search(&self.compiled, text.as_bytes(), Search::prefix(), &mut cache.matcher, &mut slots));
        if matched { Some(self.groups(&slots)) } else { None }
    }

    pub fn find_all(&self, text: &str) -> Vec<Span> {
        with_thread_cache(|cache| self.successive_matches(text, 2, cache))
            .into_iter()
            .map(|slots| (slots[0], slots[1]))
            .collect()
    }

    pub fn captures_all(&self, text: &str) -> Vec<Groups> {
        let slot_count = self.slot_count();
        with_thread_cache(|cache| self.successive_matches(text, slot_count, cache))
            .iter()
            .map(|slots| self.groups(slots))
            .collect()
    }

    fn slot_count(&self) -> usize {
        2 * (self.capture_count + 1)
    }

    fn unset_slots(&self) -> Vec<usize> {
        vec![UNSET; self.slot_count()]
    }

    fn groups(&self, slots: &[usize]) -> Groups {
        (0..=self.capture_count)
            .map(|group| {
                let (start, end) = (slots[2 * group], slots[2 * group + 1]);
                if start == UNSET || end == UNSET { None } else { Some((start, end)) }
            })
            .collect()
    }

    fn successive_matches(&self, text: &str, slot_count: usize, cache: &mut ThreadCache) -> Vec<Vec<usize>> {
        let (dfa, matcher_cache) = cache.for_regex(self);
        matcher::successive_matches(&self.compiled, text.as_bytes(), slot_count, dfa, matcher_cache)
    }

    fn find(&self, text: &str, start: usize, any_match_will_do: bool, cache: &mut ThreadCache, slots: &mut [usize]) -> bool {
        let (dfa, matcher_cache) = cache.for_regex(self);
        let options = FindOptions { start, forbid_empty_match_at: None, text_is_new_to_cache: true, any_match_will_do };
        matcher::find(&self.compiled, text.as_bytes(), options, dfa, matcher_cache, slots)
    }
}

struct CachedDfa {
    regex: Weak<usize>,
    dfa: Option<Dfa>,
}

struct ThreadCache {
    matcher: Cache,
    dfas_by_regex: HashMap<usize, CachedDfa>,
}

impl ThreadCache {
    fn for_regex(&mut self, regex: &Regex) -> (&mut Option<Dfa>, &mut Cache) {
        let identity = *regex.identity;
        if let Some(cached) = self.dfas_by_regex.get_mut(&identity) {
            return (&mut cached.dfa, &mut self.matcher);
        }
        self.dfas_by_regex.retain(|_, cached| cached.regex.strong_count() > 0);
        let cached = self
            .dfas_by_regex
            .entry(identity)
            .or_insert_with(|| CachedDfa { regex: Arc::downgrade(&regex.identity), dfa: Dfa::new(&regex.compiled.main) });
        (&mut cached.dfa, &mut self.matcher)
    }
}

thread_local! {
    static THREAD_CACHE: RefCell<ThreadCache> =
        RefCell::new(ThreadCache { matcher: Cache::new(), dfas_by_regex: HashMap::new() });
}

fn with_thread_cache<Found>(search: impl FnOnce(&mut ThreadCache) -> Found) -> Found {
    THREAD_CACHE.with(|cache| search(&mut cache.borrow_mut()))
}

fn matches_whole_text(compiled: &Compiled, text: &str) -> bool {
    with_thread_cache(|cache| matcher::search(compiled, text.as_bytes(), Search::whole_text(), &mut cache.matcher, &mut [UNSET; 2]))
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
        let matches_nothing = ast::Node::Class(class::from_ranges(Vec::new(), Vec::new(), false, false));
        let node = if branches.is_empty() { matches_nothing } else { ast::Node::Alternation(branches) };
        Ok(RegexSet { compiled: compile::compile(&node)? })
    }

    pub fn is_full_match_any(&self, text: &str) -> bool {
        matches_whole_text(&self.compiled, text)
    }
}

#[cfg(test)]
mod tests;

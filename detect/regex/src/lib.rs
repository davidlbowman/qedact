//! Regular expressions in Python's syntax, matched in time linear in the text.
//!
//! A pattern is parsed ([`parse`]), simplified ([`simplify`]) and compiled ([`compile`]) to a
//! program that a Pike VM ([`vm`]) runs, so no input makes a search backtrack: `(a+)+$` takes as
//! long on ten thousand `a`s as `a+` does. A lazy DFA ([`dfa`]) reads ahead of the Pike VM, so
//! that it runs only where a match can be. Matches are leftmost-first, as in Python's `re`, and
//! offsets are in bytes. Searches that are given no [`Cache`] use one of their thread's.
//!
//! What it has: literals, `.`, sets `[...]`, `\d \w \s \D \W \S`, `\b \B \A \Z ^ $`, groups,
//! named groups, alternation, greedy and lazy `* + ? {m} {m,} {,n} {m,n}`, the flags `i`, `m` and
//! `s` inline or scoped, and lookarounds of any width ([`look`]). What it lacks: backreferences,
//! conditionals, possessive quantifiers, verbose mode, and case folding past ASCII.

mod ast;
mod class;
mod compile;
mod dfa;
mod look;
mod parse;
mod simplify;
mod vm;

pub use parse::Flags;
pub use vm::Cache;

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use compile::Compiled;
use vm::{Search, NONE};

/// Why a pattern was refused, and the byte of the pattern where that was found.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub at: usize,
    pub reason: String,
}

/// A compiled pattern.
pub struct Regex {
    compiled: Compiled,
    captures: usize,
    /// Which regex it is, for its DFA in a cache.
    id: usize,
}

/// The next regex's id.
static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        Regex::with_flags(pattern, Flags::default())
    }

    /// As with `re.IGNORECASE`.
    pub fn new_case_insensitive(pattern: &str) -> Result<Regex, Error> {
        Regex::with_flags(pattern, Flags { ignore_case: true, ..Flags::default() })
    }

    pub fn with_flags(pattern: &str, flags: Flags) -> Result<Regex, Error> {
        let (node, captures) = parse::parse(pattern, flags)?;
        let compiled = compile::compile(&simplify::simplify(node))?;
        Ok(Regex { compiled, captures, id: NEXT_ID.fetch_add(1, Ordering::Relaxed) })
    }

    /// The number of capturing groups.
    pub fn captures_len(&self) -> usize {
        self.captures
    }

    pub fn is_match(&self, text: &str) -> bool {
        with_cache(|cache| self.is_match_with(text, cache))
    }

    pub fn is_match_with(&self, text: &str, cache: &mut Cache) -> bool {
        self.search(text, 0, None, true, true, cache, &mut [NONE; 2])
    }

    /// Whether the whole text matches, as with `re.fullmatch`.
    pub fn is_full_match(&self, text: &str) -> bool {
        with_cache(|cache| self.is_full_match_with(text, cache))
    }

    pub fn is_full_match_with(&self, text: &str, cache: &mut Cache) -> bool {
        let s = Search { start: 0, anchored: true, full: true, forbid_empty_at: None, any: true, slots: 2, fresh: true, last_start: usize::MAX };
        vm::search(&self.compiled, text, &s, cache, &mut [NONE; 2])
    }

    /// The leftmost-first match that starts at or after byte `start`, as with `re.search` from
    /// that position: lookbehinds and `\b` still see the text before it. A `start` inside a
    /// character moves to the next one.
    pub fn find_at(&self, text: &str, start: usize) -> Option<(usize, usize)> {
        let start = boundary(text, start)?;
        let mut out = [NONE; 2];
        let found = with_cache(|cache| self.search(text, start, None, true, false, cache, &mut out));
        if found { Some((out[0], out[1])) } else { None }
    }

    /// The groups of the match that `find_at` finds: entry 0 is the whole match, and a group that
    /// took no part is `None`.
    pub fn captures_at(&self, text: &str, start: usize) -> Option<Vec<Option<(usize, usize)>>> {
        let start = boundary(text, start)?;
        self.captures_from(text, start, false)
    }

    /// The groups of a match that starts the text, as with `re.match`.
    pub fn captures_prefix(&self, text: &str) -> Option<Vec<Option<(usize, usize)>>> {
        self.captures_from(text, 0, true)
    }

    fn captures_from(&self, text: &str, start: usize, anchored: bool) -> Option<Vec<Option<(usize, usize)>>> {
        let width = 2 * (self.captures + 1);
        let mut out = vec![NONE; width];
        let found = with_cache(|cache| {
            if anchored {
                let s = Search { start, anchored, full: false, forbid_empty_at: None, any: false, slots: width, fresh: true, last_start: usize::MAX };
                vm::search(&self.compiled, text, &s, cache, &mut out)
            } else {
                self.search(text, start, None, true, false, cache, &mut out)
            }
        });
        if !found {
            return None;
        }
        Some((0..=self.captures).map(|g| if out[2 * g] == NONE || out[2 * g + 1] == NONE { None } else { Some((out[2 * g], out[2 * g + 1])) }).collect())
    }

    /// The matches that don't overlap, in order, as with `re.finditer`.
    pub fn find_all(&self, text: &str) -> Vec<(usize, usize)> {
        with_cache(|cache| self.find_all_with(text, cache))
    }

    pub fn find_all_with(&self, text: &str, cache: &mut Cache) -> Vec<(usize, usize)> {
        self.each(text, 2, cache).into_iter().map(|slots| (slots[0], slots[1])).collect()
    }

    /// Each match's groups, as with `re.finditer`: entry 0 is the whole match, and a group that
    /// took no part is `None`.
    pub fn captures_all(&self, text: &str) -> Vec<Vec<Option<(usize, usize)>>> {
        with_cache(|cache| self.captures_all_with(text, cache))
    }

    pub fn captures_all_with(&self, text: &str, cache: &mut Cache) -> Vec<Vec<Option<(usize, usize)>>> {
        let width = 2 * (self.captures + 1);
        let mut all = Vec::new();
        for slots in self.each(text, width, cache) {
            let mut groups = Vec::new();
            for g in 0..=self.captures {
                let (a, b) = (slots[2 * g], slots[2 * g + 1]);
                groups.push(if a == NONE || b == NONE { None } else { Some((a, b)) });
            }
            all.push(groups);
        }
        all
    }

    /// The slots of each match that `finditer` would give.
    fn each(&self, text: &str, width: usize, cache: &mut Cache) -> Vec<Vec<usize>> {
        let mut found = Vec::new();
        let mut start = 0;
        let mut forbid = None;
        let mut fresh = true;
        let mut out = vec![NONE; width];
        while start <= text.len() && self.search(text, start, forbid, fresh, false, cache, &mut out) {
            fresh = false;
            let (a, b) = (out[0], out[1]);
            found.push(out.clone());
            forbid = if a == b { Some(b) } else { None };
            start = b;
        }
        found
    }

    /// The leftmost-first match from `start`, into `out`'s slots (2 for the match alone). This
    /// regex's DFA finds where a match can begin, and the Pike VM runs from there; where the DFA
    /// is not exact, the Pike VM tries only the starts before the DFA's match ends, and the DFA
    /// goes on after them if none is a match. `fresh` says whether the text is new to the cache;
    /// with `any`, any match will do, and `out` is left as it is.
    fn search(&self, text: &str, start: usize, forbid: Option<usize>, fresh: bool, any: bool, cache: &mut Cache, out: &mut [usize]) -> bool {
        let program = &self.compiled.main;
        let mut from = start;
        let mut fresh = fresh;
        loop {
            let dfa = cache.dfas.entry(self.id).or_insert_with(|| dfa::Dfa::new(program));
            let (begin, last_start) = match dfa {
                None => (from, usize::MAX),
                Some(machine) => match machine.find(program, text.as_bytes(), from) {
                    Some(dfa::Found::Nothing) => return false,
                    Some(dfa::Found::From(_, _)) if any && machine.exact => return true,
                    Some(dfa::Found::From(begin, end)) => {
                        if machine.exact { (begin, usize::MAX) } else { (begin, end) }
                    }
                    None => {
                        *dfa = None;
                        (from, usize::MAX)
                    }
                },
            };
            let s = Search { start: begin, anchored: false, full: false, forbid_empty_at: forbid, any, slots: out.len(), fresh, last_start };
            if vm::search(&self.compiled, text, &s, cache, out) {
                return true;
            }
            fresh = false;
            if last_start == usize::MAX {
                return false;
            }
            match boundary(text, last_start + 1) {
                Some(next) => from = next,
                None => return false,
            }
        }
    }
}

thread_local! {
    /// The memory for searches that are given none.
    static CACHE: RefCell<Cache> = RefCell::new(Cache::new());
}

/// Runs a search with this thread's cache. Searches never call out, so it is never borrowed twice.
fn with_cache<T>(search: impl FnOnce(&mut Cache) -> T) -> T {
    CACHE.with(|cache| search(&mut cache.borrow_mut()))
}

/// The first character boundary at or after `at`, if it is in the text.
fn boundary(text: &str, mut at: usize) -> Option<usize> {
    while at <= text.len() {
        if text.is_char_boundary(at) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// Several patterns, tested together.
pub struct RegexSet {
    compiled: Compiled,
}

impl RegexSet {
    pub fn new(patterns: &[&str]) -> Result<RegexSet, Error> {
        RegexSet::with_flags(patterns, Flags::default())
    }

    pub fn with_flags(patterns: &[&str], flags: Flags) -> Result<RegexSet, Error> {
        let mut branches = Vec::new();
        for (i, pattern) in patterns.iter().enumerate() {
            let (node, _) = parse::parse(pattern, flags)
                .map_err(|e| Error { at: e.at, reason: format!("pattern {}: {}", i, e.reason) })?;
            branches.push(simplify::simplify(node));
        }
        let node = if branches.is_empty() {
            ast::Node::Class(class::Class::new(Vec::new(), Vec::new(), false, false))
        } else {
            ast::Node::Alt(branches)
        };
        let compiled = compile::compile(&node)?;
        Ok(RegexSet { compiled })
    }

    /// Whether some pattern matches the whole text.
    pub fn is_full_match_any(&self, text: &str) -> bool {
        let s = Search { start: 0, anchored: true, full: true, forbid_empty_at: None, any: true, slots: 2, fresh: true, last_start: usize::MAX };
        with_cache(|cache| vm::search(&self.compiled, text, &s, cache, &mut [NONE; 2]))
    }
}

#[cfg(test)]
mod tests;

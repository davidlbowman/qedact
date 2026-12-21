//! A lazy DFA that finds where a search's Pike VM run can begin.
//!
//! It runs the program's NFA as sets of instructions, unanchored, and builds its states and their
//! transitions on ASCII as it meets them. It reports the first position where any match ends,
//! and the last position before it where no thread was under way: every match starts at or after
//! that position, so the Pike VM, which knows priorities and captures, need only start there.
//! Most of a text is thus read at a table lookup per byte.
//!
//! A state is a set of instructions waiting for the next character, with the kind of character
//! before it, which is what anchors and word boundaries ask; they are decided once the next
//! character is known. A test of the character before a position with a class, and a lookaround
//! with a program of its own, are taken to hold: the DFA then finds more than there is, which
//! keeps its answers sound but no longer exact, so the Pike VM must confirm a match. A program
//! whose states grow past [`MAX_STATES`] gets no DFA, and non-ASCII characters are stepped
//! without caching.

use std::collections::HashMap;

use crate::ast::Look;
use crate::class::is_word;
use crate::compile::{Inst, Program};
use crate::look::{char_at, char_before, SparseSet};

const MAX_STATES: usize = 4096;
const UNKNOWN: u32 = u32::MAX;
/// Flags of a transition: a match ends before its character, and its state has no threads.
const MATCHED: u32 = 1;
const IDLE: u32 = 2;

/// The kind of character before a position.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    TextStart,
    Newline,
    Word,
    Other,
}

fn kind(c: char) -> Kind {
    if c == '\n' {
        Kind::Newline
    } else if is_word(c) {
        Kind::Word
    } else {
        Kind::Other
    }
}

/// What follows a position.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Char(char),
    /// A newline that ends the text.
    FinalNewline,
    End,
}

impl Next {
    fn char(self) -> Option<char> {
        match self {
            Next::Char(c) => Some(c),
            Next::FinalNewline => Some('\n'),
            Next::End => None,
        }
    }
}

pub struct Dfa {
    /// Whether the DFA decides every assertion, so that a match it finds is one.
    pub exact: bool,
    /// Each ASCII byte's class: bytes of a class are alike to every instruction.
    classes: [u8; 128],
    stride: usize,
    /// A byte of each class.
    representatives: Vec<char>,
    states: Vec<(Vec<usize>, Kind)>,
    ids: HashMap<(Vec<usize>, Kind), u32>,
    /// `table[state * stride + class]`: the next state, shifted past the flags, or `UNKNOWN`.
    table: Vec<u32>,
    /// Whether a match ends at the end of the text, by state: unknown, no or yes.
    at_end: Vec<u8>,
    set: SparseSet,
    stack: Vec<usize>,
}

/// What a DFA run found.
pub enum Found {
    /// No match starts at or after the start.
    Nothing,
    /// No match starts before the first position, and one that the DFA allows ends at the
    /// second, the first such end.
    From(usize, usize),
}

impl Dfa {
    /// A DFA for the program, if it can have one: an anchored program needs none.
    pub fn new(program: &Program) -> Option<Dfa> {
        if program.anchored {
            return None;
        }
        let exact = !program.insts.iter().any(|i| matches!(i, Inst::LookClass { ahead: false, .. } | Inst::Around { .. }));
        let mut signatures: Vec<Vec<bool>> = Vec::new();
        let mut classes = [0u8; 128];
        let mut representatives = Vec::new();
        for b in 0..128u8 {
            let c = b as char;
            let mut signature = vec![c == '\n', is_word(c)];
            for inst in &program.insts {
                match *inst {
                    Inst::Char(x) => signature.push(x == c),
                    Inst::Class(k) | Inst::LookClass { class: k, .. } => signature.push(program.classes[k].matches(c)),
                    _ => {}
                }
            }
            let id = match signatures.iter().position(|s| *s == signature) {
                Some(id) => id,
                None => {
                    signatures.push(signature);
                    representatives.push(c);
                    signatures.len() - 1
                }
            };
            classes[b as usize] = id as u8;
        }
        if signatures.len() > 128 {
            return None;
        }
        Some(Dfa {
            exact,
            classes,
            stride: representatives.len(),
            representatives,
            states: Vec::new(),
            ids: HashMap::new(),
            table: Vec::new(),
            at_end: Vec::new(),
            set: SparseSet::new(),
            stack: Vec::new(),
        })
    }

    /// Finds the first match end at or after `start`, and where the Pike VM should begin; `None`
    /// if the DFA gave up.
    pub fn find(&mut self, program: &Program, text: &[u8], start: usize) -> Option<Found> {
        let before = match char_before(text, start) {
            Some((c, _)) => kind(c),
            None => Kind::TextStart,
        };
        let mut state = self.intern(Vec::new(), before)?;
        let mut from = start;
        let mut at = start;
        let len = text.len();
        while at < len {
            let here = at;
            let b = text[at];
            let entry = if b < 0x80 && !(b == b'\n' && at + 1 == len) {
                let slot = state as usize * self.stride + self.classes[b as usize] as usize;
                let mut entry = self.table[slot];
                if entry == UNKNOWN {
                    let c = self.representatives[self.classes[b as usize] as usize];
                    entry = self.step(program, state, Next::Char(c))?;
                    self.table[slot] = entry;
                }
                at += 1;
                entry
            } else {
                let (c, n) = char_at(text, at)?;
                let next = if c == '\n' { Next::FinalNewline } else { Next::Char(c) };
                at += n;
                self.step(program, state, next)?
            };
            if entry & MATCHED != 0 {
                return Some(Found::From(from, here));
            }
            state = entry >> 2;
            if entry & IDLE != 0 {
                from = at;
            }
        }
        let end = match self.at_end[state as usize] {
            0 => {
                let (_, matched) = self.close(program, state, Next::End);
                let known = if matched { 2 } else { 1 };
                self.at_end[state as usize] = known;
                known
            }
            known => known,
        };
        Some(if end == 2 { Found::From(from, len) } else { Found::Nothing })
    }

    /// The transition from a state over a character, with its flags.
    fn step(&mut self, program: &Program, state: u32, next: Next) -> Option<u32> {
        let (kernel, matched) = self.close(program, state, next);
        let c = next.char()?;
        let idle = kernel.is_empty();
        let target = self.intern(kernel, kind(c))?;
        Some(target << 2 | if matched { MATCHED } else { 0 } | if idle { IDLE } else { 0 })
    }

    /// The instructions that the state's threads, and a new one, reach before consuming `next`,
    /// stepped over it; and whether one of them matches first.
    fn close(&mut self, program: &Program, state: u32, next: Next) -> (Vec<usize>, bool) {
        let (kernel, before) = &self.states[state as usize];
        let before = *before;
        self.set.reset(program.insts.len());
        self.stack.clear();
        self.stack.push(0);
        self.stack.extend(kernel.iter().copied());
        let mut matched = false;
        let mut stepped = Vec::new();
        while let Some(pc) = self.stack.pop() {
            if self.set.contains(pc) {
                continue;
            }
            self.set.insert(pc);
            match program.insts[pc] {
                Inst::Jump(t) => self.stack.push(t),
                Inst::Split(a, b) => {
                    self.stack.push(b);
                    self.stack.push(a);
                }
                Inst::Save(_) => self.stack.push(pc + 1),
                Inst::Look(look) => {
                    if holds(look, before, next) {
                        self.stack.push(pc + 1);
                    }
                }
                Inst::LookClass { ahead: true, negated, class } => {
                    let inside = next.char().map(|c| program.classes[class].matches(c)).unwrap_or(false);
                    if inside != negated {
                        self.stack.push(pc + 1);
                    }
                }
                // Taken to hold.
                Inst::LookClass { ahead: false, .. } | Inst::Around { .. } => self.stack.push(pc + 1),
                Inst::Match => matched = true,
                Inst::Char(x) => {
                    if next.char() == Some(x) {
                        stepped.push(pc + 1);
                    }
                }
                Inst::Class(k) => {
                    if next.char().map(|c| program.classes[k].matches(c)).unwrap_or(false) {
                        stepped.push(pc + 1);
                    }
                }
            }
        }
        stepped.sort_unstable();
        stepped.dedup();
        (stepped, matched)
    }

    /// The id of a state, made if new; `None` once there are too many.
    fn intern(&mut self, kernel: Vec<usize>, before: Kind) -> Option<u32> {
        if let Some(&id) = self.ids.get(&(kernel.clone(), before)) {
            return Some(id);
        }
        if self.states.len() >= MAX_STATES {
            return None;
        }
        let id = self.states.len() as u32;
        self.ids.insert((kernel.clone(), before), id);
        self.states.push((kernel, before));
        self.table.resize(self.table.len() + self.stride, UNKNOWN);
        self.at_end.push(0);
        Some(id)
    }
}

/// Whether an anchor or word boundary holds between `before` and `next`.
fn holds(look: Look, before: Kind, next: Next) -> bool {
    match look {
        Look::Start => before == Kind::TextStart,
        Look::End => next == Next::End,
        Look::LineStart => before == Kind::TextStart || before == Kind::Newline,
        Look::LineEnd => next.char().map(|c| c == '\n').unwrap_or(true),
        Look::EndOrFinalNewline => next == Next::End || next == Next::FinalNewline,
        Look::Word | Look::NotWord => {
            let after = next.char().map(is_word).unwrap_or(false);
            ((before == Kind::Word) != after) == (look == Look::Word)
        }
    }
}

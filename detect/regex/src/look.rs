//! Zero-width assertions: anchors, word boundaries and lookarounds.
//!
//! A lookaround with a program of its own is decided for every position of the text at once, by
//! one sweep of an NFA simulation in linear time: a lookbehind's program runs forwards from each
//! position, and marks where it can end; a lookahead's runs backwards, and marks where it can start.
//! A sweep happens only when a search first needs that lookaround, and its result is kept for the
//! rest of the search.

use crate::ast::Look;
use crate::class::{is_word, Class};
use crate::compile::{Compiled, Inst, Program};

/// The character that starts at byte `at`, and its length. `text` is UTF-8.
pub fn char_at(text: &[u8], at: usize) -> Option<(char, usize)> {
    let b0 = *text.get(at)? as u32;
    if b0 < 0x80 {
        return Some((b0 as u8 as char, 1));
    }
    let (len, init) = if b0 < 0xE0 {
        (2, b0 & 0x1F)
    } else if b0 < 0xF0 {
        (3, b0 & 0x0F)
    } else {
        (4, b0 & 0x07)
    };
    let mut v = init;
    for k in 1..len {
        v = (v << 6) | (*text.get(at + k)? as u32 & 0x3F);
    }
    Some((char::from_u32(v).unwrap_or('\u{fffd}'), len))
}

/// The character that ends at byte `at`, and its length.
pub fn char_before(text: &[u8], at: usize) -> Option<(char, usize)> {
    if at == 0 || at > text.len() {
        return None;
    }
    let mut start = at - 1;
    while start > 0 && at - start < 4 && text[start] & 0xC0 == 0x80 {
        start -= 1;
    }
    char_at(text, start).map(|(c, _)| (c, at - start))
}

pub fn look_holds(look: Look, text: &[u8], at: usize) -> bool {
    let len = text.len();
    match look {
        Look::Start => at == 0,
        Look::End => at == len,
        Look::LineStart => at == 0 || text[at - 1] == b'\n',
        Look::LineEnd => at == len || text[at] == b'\n',
        Look::EndOrFinalNewline => at == len || (at + 1 == len && text[at] == b'\n'),
        Look::Word | Look::NotWord => {
            let before = char_before(text, at).map(|(c, _)| is_word(c)).unwrap_or(false);
            let after = char_at(text, at).map(|(c, _)| is_word(c)).unwrap_or(false);
            (before != after) == (look == Look::Word)
        }
    }
}

/// Whether the character after `at` (or before it) is in `class`.
pub fn class_holds(class: &Class, ahead: bool, text: &[u8], at: usize) -> bool {
    let c = if ahead { char_at(text, at) } else { char_before(text, at) };
    c.map(|(c, _)| class.matches(c)).unwrap_or(false)
}

/// The lookarounds decided so far in a search: for each, whether it holds at each byte.
pub struct Arounds {
    marks: Vec<Option<Vec<bool>>>,
}

impl Arounds {
    pub fn new() -> Arounds {
        Arounds { marks: Vec::new() }
    }

    /// Forgets what was decided, for a new text.
    pub fn reset(&mut self, count: usize) {
        self.marks.clear();
        self.marks.resize(count, None);
    }

    /// Whether lookaround `index` (not negated) holds at `at`, sweeping the text if need be.
    pub fn holds(&mut self, compiled: &Compiled, text: &[u8], index: usize, at: usize) -> bool {
        self.decide(compiled, text, index);
        match &self.marks[index] {
            Some(marks) => marks[at],
            None => false,
        }
    }

    fn decide(&mut self, compiled: &Compiled, text: &[u8], index: usize) {
        if self.marks[index].is_some() {
            return;
        }
        let around = &compiled.arounds[index];
        for &inner in &around.uses {
            self.decide(compiled, text, inner);
        }
        let marks = sweep(&around.program, around.ahead, text, self);
        self.marks[index] = Some(marks);
    }

    /// What a decided lookaround gives at `at`.
    fn decided(&self, index: usize, at: usize) -> bool {
        match &self.marks[index] {
            Some(marks) => marks[at],
            None => false,
        }
    }
}

/// A set of program counters, in insertion order, cleared in constant time.
pub struct SparseSet {
    dense: Vec<usize>,
    sparse: Vec<usize>,
    len: usize,
}

impl SparseSet {
    pub fn new() -> SparseSet {
        SparseSet { dense: Vec::new(), sparse: Vec::new(), len: 0 }
    }

    /// Empties the set, and makes room for counters below `size`.
    pub fn reset(&mut self, size: usize) {
        if self.sparse.len() < size {
            self.sparse.resize(size, 0);
            self.dense.resize(size, 0);
        }
        self.len = 0;
    }

    pub fn contains(&self, pc: usize) -> bool {
        let i = self.sparse[pc];
        i < self.len && self.dense[i] == pc
    }

    /// Adds `pc`, which must not be in the set yet.
    pub fn insert(&mut self, pc: usize) {
        self.dense[self.len] = pc;
        self.sparse[pc] = self.len;
        self.len += 1;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn get(&self, i: usize) -> usize {
        self.dense[i]
    }
}

/// Marks each position where `program` can start (if `backwards`) or end a match.
fn sweep(program: &Program, backwards: bool, text: &[u8], arounds: &Arounds) -> Vec<bool> {
    let size = program.insts.len();
    let mut marks = vec![false; text.len() + 1];
    let mut current = SparseSet::new();
    let mut next = SparseSet::new();
    current.reset(size);
    next.reset(size);
    let mut stack = Vec::new();
    let mut at = if backwards { text.len() } else { 0 };
    loop {
        follow(program, arounds, text, &mut current, &mut stack, 0, at);
        let step = if backwards { char_before(text, at) } else { char_at(text, at) };
        next.reset(size);
        for i in 0..current.len() {
            let pc = current.get(i);
            let moves = match program.insts[pc] {
                Inst::Match => {
                    marks[at] = true;
                    false
                }
                Inst::Char(c) => step.map(|(s, _)| s == c).unwrap_or(false),
                Inst::Class(k) => step.map(|(s, _)| program.classes[k].matches(s)).unwrap_or(false),
                _ => false,
            };
            if moves {
                if let Some((_, len)) = step {
                    let to = if backwards { at - len } else { at + len };
                    follow(program, arounds, text, &mut next, &mut stack, pc + 1, to);
                }
            }
        }
        let Some((_, len)) = step else { break };
        at = if backwards { at - len } else { at + len };
        std::mem::swap(&mut current, &mut next);
    }
    marks
}

/// Adds `pc` and what it leads to without consuming text, at position `at`.
fn follow(
    program: &Program,
    arounds: &Arounds,
    text: &[u8],
    set: &mut SparseSet,
    stack: &mut Vec<usize>,
    pc: usize,
    at: usize,
) {
    stack.push(pc);
    while let Some(pc) = stack.pop() {
        if set.contains(pc) {
            continue;
        }
        set.insert(pc);
        match program.insts[pc] {
            Inst::Jump(t) => stack.push(t),
            Inst::Split(a, b) => {
                stack.push(b);
                stack.push(a);
            }
            Inst::Save(_) => stack.push(pc + 1),
            Inst::Look(look) => {
                if look_holds(look, text, at) {
                    stack.push(pc + 1);
                }
            }
            Inst::LookClass { ahead, negated, class } => {
                if class_holds(&program.classes[class], ahead, text, at) != negated {
                    stack.push(pc + 1);
                }
            }
            Inst::Around { index, negated } => {
                if arounds.decided(index, at) != negated {
                    stack.push(pc + 1);
                }
            }
            Inst::Char(_) | Inst::Class(_) | Inst::Match => {}
        }
    }
}

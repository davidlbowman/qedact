use std::collections::HashMap;

use crate::ast::Assertion;
use crate::class::is_word;
use crate::compile::{Instruction, Program};
use crate::look::{char_at, char_before, SparseSet};

const MAX_STATES: usize = 4096;
const MAX_BYTE_CLASSES: usize = 128;
const UNKNOWN_TRANSITION: u32 = u32::MAX;
const MATCH_ENDS_BEFORE_CHAR: u32 = 1;
const TARGET_HAS_NO_THREADS: u32 = 2;
const TRANSITION_FLAG_BITS: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CharBefore {
    TextStart,
    Newline,
    Word,
    Other,
}

impl CharBefore {
    fn of(character: char) -> CharBefore {
        if character == '\n' {
            CharBefore::Newline
        } else if is_word(character) {
            CharBefore::Word
        } else {
            CharBefore::Other
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CharAfter {
    Char(char),
    FinalNewline,
    TextEnd,
}

impl CharAfter {
    fn char(self) -> Option<char> {
        match self {
            CharAfter::Char(character) => Some(character),
            CharAfter::FinalNewline => Some('\n'),
            CharAfter::TextEnd => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum MatchAtTextEnd {
    Unknown,
    No,
    Yes,
}

type StateKey = (Vec<usize>, CharBefore);

pub struct Dfa {
    pub exact: bool,
    byte_classes: [u8; 128],
    byte_class_count: usize,
    byte_class_representatives: Vec<char>,
    states: Vec<StateKey>,
    state_ids: HashMap<StateKey, u32>,
    transitions: Vec<u32>,
    match_at_text_end: Vec<MatchAtTextEnd>,
    visited: SparseSet,
    pending: Vec<usize>,
}

pub enum Found {
    Nothing,
    Candidate { earliest_start: usize, first_end: usize },
}

impl Dfa {
    pub fn new(program: &Program) -> Option<Dfa> {
        if program.anchored_at_text_start {
            return None;
        }
        let decides_every_assertion = !program.instructions.iter().any(|instruction| {
            matches!(instruction, Instruction::NeighbourInClass { ahead: false, .. } | Instruction::Lookaround { .. })
        });
        let mut signatures: Vec<Vec<bool>> = Vec::new();
        let mut byte_classes = [0u8; 128];
        let mut byte_class_representatives = Vec::new();
        for byte in 0..128u8 {
            let character = byte as char;
            let signature = byte_signature(program, character);
            let class = match signatures.iter().position(|known| *known == signature) {
                Some(class) => class,
                None => {
                    signatures.push(signature);
                    byte_class_representatives.push(character);
                    signatures.len() - 1
                }
            };
            byte_classes[byte as usize] = class as u8;
        }
        if signatures.len() > MAX_BYTE_CLASSES {
            return None;
        }
        Some(Dfa {
            exact: decides_every_assertion,
            byte_classes,
            byte_class_count: byte_class_representatives.len(),
            byte_class_representatives,
            states: Vec::new(),
            state_ids: HashMap::new(),
            transitions: Vec::new(),
            match_at_text_end: Vec::new(),
            visited: SparseSet::new(),
            pending: Vec::new(),
        })
    }

    pub fn find(&mut self, program: &Program, text: &[u8], start: usize) -> Option<Found> {
        let before = match char_before(text, start) {
            Some((character, _)) => CharBefore::of(character),
            None => CharBefore::TextStart,
        };
        let mut state = self.state_id(Vec::new(), before)?;
        let mut earliest_start = start;
        let mut at = start;
        let length = text.len();
        while at < length {
            let char_start = at;
            let byte = text[at];
            let is_cacheable_ascii = byte < 0x80 && !(byte == b'\n' && at + 1 == length);
            let transition = if is_cacheable_ascii {
                at += 1;
                self.cached_transition(program, state, byte)?
            } else {
                let (character, character_length) = char_at(text, at)?;
                let after = if character == '\n' { CharAfter::FinalNewline } else { CharAfter::Char(character) };
                at += character_length;
                self.transition(program, state, after)?
            };
            if transition & MATCH_ENDS_BEFORE_CHAR != 0 {
                return Some(Found::Candidate { earliest_start, first_end: char_start });
            }
            state = transition >> TRANSITION_FLAG_BITS;
            if transition & TARGET_HAS_NO_THREADS != 0 {
                earliest_start = at;
            }
        }
        let matches_at_end = match self.match_at_text_end[state as usize] {
            MatchAtTextEnd::Unknown => {
                let (_, matched) = self.step(program, state, CharAfter::TextEnd);
                let known = if matched { MatchAtTextEnd::Yes } else { MatchAtTextEnd::No };
                self.match_at_text_end[state as usize] = known;
                known
            }
            known => known,
        };
        Some(if matches_at_end == MatchAtTextEnd::Yes {
            Found::Candidate { earliest_start, first_end: length }
        } else {
            Found::Nothing
        })
    }

    fn cached_transition(&mut self, program: &Program, state: u32, byte: u8) -> Option<u32> {
        let class = self.byte_classes[byte as usize] as usize;
        let slot = state as usize * self.byte_class_count + class;
        if self.transitions[slot] == UNKNOWN_TRANSITION {
            let representative = self.byte_class_representatives[class];
            self.transitions[slot] = self.transition(program, state, CharAfter::Char(representative))?;
        }
        Some(self.transitions[slot])
    }

    fn transition(&mut self, program: &Program, state: u32, after: CharAfter) -> Option<u32> {
        let (stepped, matched) = self.step(program, state, after);
        let character = after.char()?;
        let has_no_threads = stepped.is_empty();
        let target = self.state_id(stepped, CharBefore::of(character))?;
        let match_flag = if matched { MATCH_ENDS_BEFORE_CHAR } else { 0 };
        let idle_flag = if has_no_threads { TARGET_HAS_NO_THREADS } else { 0 };
        Some(target << TRANSITION_FLAG_BITS | match_flag | idle_flag)
    }

    fn step(&mut self, program: &Program, state: u32, after: CharAfter) -> (Vec<usize>, bool) {
        let (waiting, before) = &self.states[state as usize];
        let before = *before;
        self.visited.clear_with_capacity(program.instructions.len());
        self.pending.clear();
        self.pending.push(0);
        self.pending.extend(waiting.iter().copied());
        let mut matched = false;
        let mut stepped = Vec::new();
        let after_char = after.char();
        while let Some(index) = self.pending.pop() {
            if self.visited.contains(index) {
                continue;
            }
            self.visited.insert(index);
            match program.instructions[index] {
                Instruction::Jump(target) => self.pending.push(target),
                Instruction::Split { preferred, other } => {
                    self.pending.push(other);
                    self.pending.push(preferred);
                }
                Instruction::SaveSlot(_) => self.pending.push(index + 1),
                Instruction::Assertion(assertion) => {
                    if assertion_holds_between(assertion, before, after) {
                        self.pending.push(index + 1);
                    }
                }
                Instruction::NeighbourInClass { ahead: true, negated, class } => {
                    let inside = after_char.map(|character| program.classes[class].matches(character)).unwrap_or(false);
                    if inside != negated {
                        self.pending.push(index + 1);
                    }
                }
                Instruction::NeighbourInClass { ahead: false, .. } | Instruction::Lookaround { .. } => {
                    self.pending.push(index + 1)
                }
                Instruction::Match => matched = true,
                Instruction::Char(expected) => {
                    if after_char == Some(expected) {
                        stepped.push(index + 1);
                    }
                }
                Instruction::Class(class) => {
                    if after_char.map(|character| program.classes[class].matches(character)).unwrap_or(false) {
                        stepped.push(index + 1);
                    }
                }
            }
        }
        stepped.sort_unstable();
        stepped.dedup();
        (stepped, matched)
    }

    fn state_id(&mut self, waiting: Vec<usize>, before: CharBefore) -> Option<u32> {
        let key = (waiting, before);
        if let Some(&id) = self.state_ids.get(&key) {
            return Some(id);
        }
        if self.states.len() >= MAX_STATES {
            return None;
        }
        let id = self.states.len() as u32;
        self.state_ids.insert(key.clone(), id);
        self.states.push(key);
        self.transitions.resize(self.transitions.len() + self.byte_class_count, UNKNOWN_TRANSITION);
        self.match_at_text_end.push(MatchAtTextEnd::Unknown);
        Some(id)
    }
}

fn byte_signature(program: &Program, character: char) -> Vec<bool> {
    let mut signature = vec![character == '\n', is_word(character)];
    for instruction in &program.instructions {
        match *instruction {
            Instruction::Char(expected) => signature.push(expected == character),
            Instruction::Class(class) | Instruction::NeighbourInClass { class, .. } => {
                signature.push(program.classes[class].matches(character))
            }
            _ => {}
        }
    }
    signature
}

fn assertion_holds_between(assertion: Assertion, before: CharBefore, after: CharAfter) -> bool {
    match assertion {
        Assertion::TextStart => before == CharBefore::TextStart,
        Assertion::TextEnd => after == CharAfter::TextEnd,
        Assertion::LineStart => before == CharBefore::TextStart || before == CharBefore::Newline,
        Assertion::LineEnd => after.char().map(|character| character == '\n').unwrap_or(true),
        Assertion::TextEndOrFinalNewline => after == CharAfter::TextEnd || after == CharAfter::FinalNewline,
        Assertion::WordBoundary | Assertion::NotWordBoundary => {
            let word_after = after.char().map(is_word).unwrap_or(false);
            ((before == CharBefore::Word) != word_after) == (assertion == Assertion::WordBoundary)
        }
    }
}

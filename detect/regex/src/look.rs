use crate::ast::Assertion;
use crate::class::{is_word, Class};
use crate::compile::{Compiled, Instruction, Program};

pub fn char_at(text: &[u8], at: usize) -> Option<(char, usize)> {
    let lead_byte = *text.get(at)? as u32;
    if lead_byte < 0x80 {
        return Some((lead_byte as u8 as char, 1));
    }
    let (length, lead_bits) = if lead_byte < 0xE0 {
        (2, lead_byte & 0x1F)
    } else if lead_byte < 0xF0 {
        (3, lead_byte & 0x0F)
    } else {
        (4, lead_byte & 0x07)
    };
    let mut code = lead_bits;
    for continuation in 1..length {
        code = (code << 6) | (*text.get(at + continuation)? as u32 & 0x3F);
    }
    Some((char::from_u32(code).unwrap_or('\u{fffd}'), length))
}

pub fn char_before(text: &[u8], at: usize) -> Option<(char, usize)> {
    if at == 0 || at > text.len() {
        return None;
    }
    let mut start = at - 1;
    while start > 0 && at - start < 4 && text[start] & 0xC0 == 0x80 {
        start -= 1;
    }
    char_at(text, start).map(|(character, _)| (character, at - start))
}

pub fn assertion_holds(assertion: Assertion, text: &[u8], at: usize) -> bool {
    let length = text.len();
    match assertion {
        Assertion::TextStart => at == 0,
        Assertion::TextEnd => at == length,
        Assertion::LineStart => at == 0 || text[at - 1] == b'\n',
        Assertion::LineEnd => at == length || text[at] == b'\n',
        Assertion::TextEndOrFinalNewline => at == length || (at + 1 == length && text[at] == b'\n'),
        Assertion::WordBoundary | Assertion::NotWordBoundary => {
            let word_before = char_before(text, at).map(|(character, _)| is_word(character)).unwrap_or(false);
            let word_after = char_at(text, at).map(|(character, _)| is_word(character)).unwrap_or(false);
            (word_before != word_after) == (assertion == Assertion::WordBoundary)
        }
    }
}

pub fn neighbour_in_class(class: &Class, ahead: bool, text: &[u8], at: usize) -> bool {
    let neighbour = if ahead { char_at(text, at) } else { char_before(text, at) };
    neighbour.map(|(character, _)| class.matches(character)).unwrap_or(false)
}

pub struct Lookarounds {
    holds_at_each_byte: Vec<Option<Vec<bool>>>,
}

impl Lookarounds {
    pub fn new() -> Lookarounds {
        Lookarounds { holds_at_each_byte: Vec::new() }
    }

    pub fn forget(&mut self, lookaround_count: usize) {
        self.holds_at_each_byte.clear();
        self.holds_at_each_byte.resize(lookaround_count, None);
    }

    pub fn holds(&mut self, compiled: &Compiled, text: &[u8], index: usize, at: usize) -> bool {
        self.decide(compiled, text, index);
        self.decided_holds(index, at)
    }

    fn decide(&mut self, compiled: &Compiled, text: &[u8], index: usize) {
        if self.holds_at_each_byte[index].is_some() {
            return;
        }
        let lookaround = &compiled.lookarounds[index];
        for &nested in &lookaround.nested_lookarounds {
            self.decide(compiled, text, nested);
        }
        let holds = sweep(&lookaround.program, lookaround.ahead, text, self);
        self.holds_at_each_byte[index] = Some(holds);
    }

    fn decided_holds(&self, index: usize, at: usize) -> bool {
        match &self.holds_at_each_byte[index] {
            Some(holds) => holds[at],
            None => false,
        }
    }
}

pub struct SparseSet {
    dense: Vec<usize>,
    sparse: Vec<usize>,
    length: usize,
}

impl SparseSet {
    pub fn new() -> SparseSet {
        SparseSet { dense: Vec::new(), sparse: Vec::new(), length: 0 }
    }

    pub fn clear_with_capacity(&mut self, capacity: usize) {
        if self.sparse.len() < capacity {
            self.sparse.resize(capacity, 0);
            self.dense.resize(capacity, 0);
        }
        self.length = 0;
    }

    pub fn contains(&self, value: usize) -> bool {
        let slot = self.sparse[value];
        slot < self.length && self.dense[slot] == value
    }

    pub fn insert(&mut self, value: usize) {
        self.dense[self.length] = value;
        self.sparse[value] = self.length;
        self.length += 1;
    }

    pub fn len(&self) -> usize {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    pub fn get(&self, position: usize) -> usize {
        self.dense[position]
    }
}

fn sweep(program: &Program, backwards: bool, text: &[u8], lookarounds: &Lookarounds) -> Vec<bool> {
    let capacity = program.instructions.len();
    let mut holds = vec![false; text.len() + 1];
    let mut current = SparseSet::new();
    let mut next = SparseSet::new();
    current.clear_with_capacity(capacity);
    next.clear_with_capacity(capacity);
    let mut pending = Vec::new();
    let mut at = if backwards { text.len() } else { 0 };
    loop {
        add_thread(program, lookarounds, text, &mut current, &mut pending, 0, at);
        let step = if backwards { char_before(text, at) } else { char_at(text, at) };
        next.clear_with_capacity(capacity);
        for position in 0..current.len() {
            let index = current.get(position);
            let consumes_step = match program.instructions[index] {
                Instruction::Match => {
                    holds[at] = true;
                    false
                }
                Instruction::Char(expected) => step.map(|(character, _)| character == expected).unwrap_or(false),
                Instruction::Class(class) => step.map(|(character, _)| program.classes[class].matches(character)).unwrap_or(false),
                _ => false,
            };
            if let (true, Some((_, length))) = (consumes_step, step) {
                let to = if backwards { at - length } else { at + length };
                add_thread(program, lookarounds, text, &mut next, &mut pending, index + 1, to);
            }
        }
        let Some((_, length)) = step else { break };
        at = if backwards { at - length } else { at + length };
        std::mem::swap(&mut current, &mut next);
    }
    holds
}

fn add_thread(
    program: &Program,
    lookarounds: &Lookarounds,
    text: &[u8],
    threads: &mut SparseSet,
    pending: &mut Vec<usize>,
    start: usize,
    at: usize,
) {
    pending.push(start);
    while let Some(index) = pending.pop() {
        if threads.contains(index) {
            continue;
        }
        threads.insert(index);
        match program.instructions[index] {
            Instruction::Jump(target) => pending.push(target),
            Instruction::Split { preferred, other } => {
                pending.push(other);
                pending.push(preferred);
            }
            Instruction::SaveSlot(_) => pending.push(index + 1),
            Instruction::Assertion(assertion) => {
                if assertion_holds(assertion, text, at) {
                    pending.push(index + 1);
                }
            }
            Instruction::NeighbourInClass { ahead, negated, class } => {
                if neighbour_in_class(&program.classes[class], ahead, text, at) != negated {
                    pending.push(index + 1);
                }
            }
            Instruction::Lookaround { index: lookaround, negated } => {
                if lookarounds.decided_holds(lookaround, at) != negated {
                    pending.push(index + 1);
                }
            }
            Instruction::Char(_) | Instruction::Class(_) | Instruction::Match => {}
        }
    }
}

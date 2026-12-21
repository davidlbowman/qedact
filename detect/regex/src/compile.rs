use crate::ast::{Assertion, Node};
use crate::class::Class;
use crate::Error;

const MAX_INSTRUCTIONS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Instruction {
    Char(char),
    Class(usize),
    Split { preferred: usize, other: usize },
    Jump(usize),
    SaveSlot(usize),
    Assertion(Assertion),
    NeighbourInClass { ahead: bool, negated: bool, class: usize },
    Lookaround { index: usize, negated: bool },
    Match,
}

pub struct Program {
    pub instructions: Vec<Instruction>,
    pub classes: Vec<Class>,
    pub first_bytes_of_nonempty_match: Option<Vec<bool>>,
    pub anchored_at_text_start: bool,
}

pub struct LookaroundProgram {
    pub program: Program,
    pub ahead: bool,
    pub nested_lookarounds: Vec<usize>,
}

pub struct Compiled {
    pub main: Program,
    pub lookarounds: Vec<LookaroundProgram>,
}

pub fn compile(node: &Node) -> Result<Compiled, Error> {
    let mut compiler = Compiler { lookarounds: Vec::new(), lookaround_instruction_count: 0 };
    let mut builder = Builder::new(true);
    compiler.emit(&mut builder, node, false)?;
    builder.push(Instruction::Match);
    let main = builder.finish(starts_at_text_start(node));
    Ok(Compiled { main, lookarounds: compiler.lookarounds })
}

fn starts_at_text_start(node: &Node) -> bool {
    match node {
        Node::Assertion(Assertion::TextStart) => true,
        Node::Concatenation(items) => items.first().map(starts_at_text_start).unwrap_or(false),
        Node::Capture { node, .. } => starts_at_text_start(node),
        Node::Alternation(branches) => branches.iter().all(starts_at_text_start),
        _ => false,
    }
}

fn split(greedy: bool, repeat: usize, exit: usize) -> Instruction {
    if greedy {
        Instruction::Split { preferred: repeat, other: exit }
    } else {
        Instruction::Split { preferred: exit, other: repeat }
    }
}

struct Builder {
    instructions: Vec<Instruction>,
    classes: Vec<Class>,
    records_captures: bool,
}

impl Builder {
    fn new(records_captures: bool) -> Builder {
        Builder { instructions: Vec::new(), classes: Vec::new(), records_captures }
    }

    fn push(&mut self, instruction: Instruction) -> usize {
        self.instructions.push(instruction);
        self.instructions.len() - 1
    }

    fn next_index(&self) -> usize {
        self.instructions.len()
    }

    fn class_index(&mut self, class: &Class) -> usize {
        if let Some(index) = self.classes.iter().position(|known| known == class) {
            return index;
        }
        self.classes.push(class.clone());
        self.classes.len() - 1
    }

    fn finish(self, anchored_at_text_start: bool) -> Program {
        let first_bytes_of_nonempty_match = first_bytes_of_nonempty_match(&self.instructions, &self.classes);
        Program { instructions: self.instructions, classes: self.classes, first_bytes_of_nonempty_match, anchored_at_text_start }
    }
}

struct Compiler {
    lookarounds: Vec<LookaroundProgram>,
    lookaround_instruction_count: usize,
}

impl Compiler {
    fn check_size(&self, builder: &Builder) -> Result<(), Error> {
        if self.lookaround_instruction_count + builder.instructions.len() > MAX_INSTRUCTIONS {
            return Err(Error { at: 0, reason: "pattern is too large".to_string() });
        }
        Ok(())
    }

    fn emit(&mut self, builder: &mut Builder, node: &Node, reverse: bool) -> Result<(), Error> {
        match node {
            Node::Empty => {}
            Node::Char(character) => {
                builder.push(Instruction::Char(*character));
            }
            Node::Class(class) => {
                let index = builder.class_index(class);
                builder.push(Instruction::Class(index));
            }
            Node::Assertion(assertion) => {
                builder.push(Instruction::Assertion(*assertion));
            }
            Node::Capture { index, node: inner } => {
                let records = builder.records_captures;
                if records {
                    builder.push(Instruction::SaveSlot(2 * index));
                }
                self.emit(builder, inner, reverse)?;
                if records {
                    builder.push(Instruction::SaveSlot(2 * index + 1));
                }
            }
            Node::Concatenation(items) => {
                if reverse {
                    for item in items.iter().rev() {
                        self.emit(builder, item, reverse)?;
                    }
                } else {
                    for item in items {
                        self.emit(builder, item, reverse)?;
                    }
                }
            }
            Node::Alternation(branches) => self.alternation(builder, branches, reverse)?,
            Node::Repetition { node: inner, min, max, greedy } => {
                self.repetition(builder, inner, *min, *max, *greedy, reverse)?;
            }
            Node::Lookaround { node: inner, ahead, negated } => {
                let single_char_class = match inner.as_ref() {
                    Node::Char(character) => Some(Class::of_char(*character, false)),
                    Node::Class(class) => Some(class.clone()),
                    _ => None,
                };
                match single_char_class {
                    Some(class) => {
                        let class = builder.class_index(&class);
                        builder.push(Instruction::NeighbourInClass { ahead: *ahead, negated: *negated, class });
                    }
                    None => {
                        let index = self.compile_lookaround(inner, *ahead)?;
                        builder.push(Instruction::Lookaround { index, negated: *negated });
                    }
                }
            }
        }
        self.check_size(builder)
    }

    fn alternation(&mut self, builder: &mut Builder, branches: &[Node], reverse: bool) -> Result<(), Error> {
        let mut exits = Vec::new();
        for (position, branch) in branches.iter().enumerate() {
            let is_last = position + 1 == branches.len();
            if is_last {
                self.emit(builder, branch, reverse)?;
                continue;
            }
            let split = builder.push(Instruction::Split { preferred: 0, other: 0 });
            self.emit(builder, branch, reverse)?;
            exits.push(builder.push(Instruction::Jump(0)));
            builder.instructions[split] = Instruction::Split { preferred: split + 1, other: builder.next_index() };
        }
        let end = builder.next_index();
        for exit in exits {
            builder.instructions[exit] = Instruction::Jump(end);
        }
        Ok(())
    }

    fn repetition(
        &mut self,
        builder: &mut Builder,
        inner: &Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        reverse: bool,
    ) -> Result<(), Error> {
        let unbounded_after_one = max.is_none() && min > 0;
        let required_copies = if unbounded_after_one { min - 1 } else { min };
        for _ in 0..required_copies {
            self.emit(builder, inner, reverse)?;
        }
        match max {
            None if unbounded_after_one => {
                let top = builder.next_index();
                self.emit(builder, inner, reverse)?;
                let exit = builder.next_index() + 1;
                builder.push(split(greedy, top, exit));
            }
            None => {
                let split_at = builder.push(Instruction::Split { preferred: 0, other: 0 });
                self.emit(builder, inner, reverse)?;
                builder.push(Instruction::Jump(split_at));
                builder.instructions[split_at] = split(greedy, split_at + 1, builder.next_index());
            }
            Some(max) => {
                let mut splits = Vec::new();
                for _ in min..max {
                    splits.push(builder.push(Instruction::Split { preferred: 0, other: 0 }));
                    self.emit(builder, inner, reverse)?;
                }
                let exit = builder.next_index();
                for split_at in splits {
                    builder.instructions[split_at] = split(greedy, split_at + 1, exit);
                }
            }
        }
        Ok(())
    }

    fn compile_lookaround(&mut self, body: &Node, ahead: bool) -> Result<usize, Error> {
        let mut builder = Builder::new(false);
        let runs_backwards_from_text_end = ahead;
        self.emit(&mut builder, body, runs_backwards_from_text_end)?;
        builder.push(Instruction::Match);
        let nested_lookarounds = builder
            .instructions
            .iter()
            .filter_map(|instruction| match instruction {
                Instruction::Lookaround { index, .. } => Some(*index),
                _ => None,
            })
            .collect();
        self.lookaround_instruction_count += builder.instructions.len();
        self.lookarounds.push(LookaroundProgram { program: builder.finish(false), ahead, nested_lookarounds });
        Ok(self.lookarounds.len() - 1)
    }
}

fn first_bytes_of_nonempty_match(instructions: &[Instruction], classes: &[Class]) -> Option<Vec<bool>> {
    let mut first_bytes = [false; 256];
    let mut seen = vec![false; instructions.len()];
    let mut pending = vec![0usize];
    while let Some(index) = pending.pop() {
        if index >= instructions.len() || seen[index] {
            continue;
        }
        seen[index] = true;
        match instructions[index] {
            Instruction::Char(character) => {
                let mut utf8 = [0u8; 4];
                let lead_byte = character.encode_utf8(&mut utf8).as_bytes()[0];
                first_bytes[lead_byte as usize] = true;
            }
            Instruction::Class(class) => classes[class].mark_first_utf8_bytes(&mut first_bytes),
            Instruction::Split { preferred, other } => {
                pending.push(preferred);
                pending.push(other);
            }
            Instruction::Jump(target) => pending.push(target),
            Instruction::SaveSlot(_)
            | Instruction::Assertion(_)
            | Instruction::NeighbourInClass { .. }
            | Instruction::Lookaround { .. } => pending.push(index + 1),
            Instruction::Match => return None,
        }
    }
    Some(first_bytes.to_vec())
}

//! Trees compiled to programs for the Pike VM.
//!
//! A lookaround whose body is one character becomes a test of the neighbouring character. Any
//! other body gets a program of its own, which [`crate::look`] sweeps once over the text: a
//! lookahead's is compiled backwards, so that it can be run from the end of the text.

use crate::ast::{Look, Node};
use crate::class::Class;
use crate::Error;

/// The most instructions that a pattern may compile to, its lookarounds' included.
const MAX_INSTS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Inst {
    Char(char),
    Class(usize),
    /// Follow both, preferring the first.
    Split(usize, usize),
    Jump(usize),
    /// Record the position in a capture slot.
    Save(usize),
    Look(Look),
    /// Whether the character after (or before) the position is in a class.
    LookClass { ahead: bool, negated: bool, class: usize },
    /// Whether a lookaround with its own program holds at the position.
    Around { index: usize, negated: bool },
    Match,
}

pub struct Program {
    pub insts: Vec<Inst>,
    pub classes: Vec<Class>,
    /// The bytes a match can start with, if it can't be empty.
    pub first_bytes: Option<Vec<bool>>,
    /// Whether a match can only start at the start of the text.
    pub anchored: bool,
}

/// A lookaround with a program of its own.
pub struct Around {
    pub program: Program,
    pub ahead: bool,
    /// The lookarounds that its program tests.
    pub uses: Vec<usize>,
}

/// A pattern's program, and those of its lookarounds.
pub struct Compiled {
    pub main: Program,
    pub arounds: Vec<Around>,
}

pub fn compile(node: &Node) -> Result<Compiled, Error> {
    let mut c = Compiler { arounds: Vec::new(), size: 0 };
    let mut b = Builder::new(true);
    c.emit(&mut b, node, false)?;
    b.push(Inst::Match);
    let anchored = starts_anchored(node);
    let main = b.finish(anchored);
    Ok(Compiled { main, arounds: c.arounds })
}

fn starts_anchored(node: &Node) -> bool {
    match node {
        Node::Look(Look::Start) => true,
        Node::Concat(items) => items.first().map(starts_anchored).unwrap_or(false),
        Node::Capture(_, inner) => starts_anchored(inner),
        Node::Alt(branches) => branches.iter().all(starts_anchored),
        _ => false,
    }
}

struct Builder {
    insts: Vec<Inst>,
    classes: Vec<Class>,
    captures: bool,
}

impl Builder {
    fn new(captures: bool) -> Builder {
        Builder { insts: Vec::new(), classes: Vec::new(), captures }
    }

    fn push(&mut self, inst: Inst) -> usize {
        self.insts.push(inst);
        self.insts.len() - 1
    }

    fn class(&mut self, class: &Class) -> usize {
        for (i, c) in self.classes.iter().enumerate() {
            if c == class {
                return i;
            }
        }
        self.classes.push(class.clone());
        self.classes.len() - 1
    }

    fn finish(self, anchored: bool) -> Program {
        let first_bytes = first_bytes(&self.insts, &self.classes);
        Program { insts: self.insts, classes: self.classes, first_bytes, anchored }
    }
}

struct Compiler {
    arounds: Vec<Around>,
    /// The instructions of the finished lookaround programs.
    size: usize,
}

impl Compiler {
    fn check(&self, b: &Builder) -> Result<(), Error> {
        if self.size + b.insts.len() > MAX_INSTS {
            return Err(Error { at: 0, reason: "pattern is too large".to_string() });
        }
        Ok(())
    }

    /// Emits `node`, reading its sequences backwards if `reverse`.
    fn emit(&mut self, b: &mut Builder, node: &Node, reverse: bool) -> Result<(), Error> {
        match node {
            Node::Empty => {}
            Node::Char(c) => {
                b.push(Inst::Char(*c));
            }
            Node::Class(class) => {
                let k = b.class(class);
                b.push(Inst::Class(k));
            }
            Node::Look(look) => {
                b.push(Inst::Look(*look));
            }
            Node::Capture(index, inner) => {
                if b.captures {
                    b.push(Inst::Save(2 * index));
                    self.emit(b, inner, reverse)?;
                    b.push(Inst::Save(2 * index + 1));
                } else {
                    self.emit(b, inner, reverse)?;
                }
            }
            Node::Concat(items) => {
                if reverse {
                    for item in items.iter().rev() {
                        self.emit(b, item, reverse)?;
                    }
                } else {
                    for item in items {
                        self.emit(b, item, reverse)?;
                    }
                }
            }
            Node::Alt(branches) => {
                let mut exits = Vec::new();
                for (k, branch) in branches.iter().enumerate() {
                    if k + 1 < branches.len() {
                        let split = b.push(Inst::Split(0, 0));
                        self.emit(b, branch, reverse)?;
                        exits.push(b.push(Inst::Jump(0)));
                        let next = b.insts.len();
                        b.insts[split] = Inst::Split(split + 1, next);
                    } else {
                        self.emit(b, branch, reverse)?;
                    }
                }
                let end = b.insts.len();
                for e in exits {
                    b.insts[e] = Inst::Jump(end);
                }
            }
            Node::Repeat { node: inner, min, max, greedy } => {
                self.repeat(b, inner, *min, *max, *greedy, reverse)?;
            }
            Node::Around { node: inner, ahead, negated } => {
                let one = match inner.as_ref() {
                    Node::Char(c) => Some(Class::of_char(*c, false)),
                    Node::Class(class) => Some(class.clone()),
                    _ => None,
                };
                match one {
                    Some(class) => {
                        let k = b.class(&class);
                        b.push(Inst::LookClass { ahead: *ahead, negated: *negated, class: k });
                    }
                    None => {
                        let index = self.around(inner, *ahead)?;
                        b.push(Inst::Around { index, negated: *negated });
                    }
                }
            }
        }
        self.check(b)
    }

    fn repeat(
        &mut self,
        b: &mut Builder,
        inner: &Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        reverse: bool,
    ) -> Result<(), Error> {
        let fixed = match max {
            None if min > 0 => min - 1,
            _ => min,
        };
        for _ in 0..fixed {
            self.emit(b, inner, reverse)?;
        }
        match max {
            None if min > 0 => {
                // The last required copy loops back on itself.
                let top = b.insts.len();
                self.emit(b, inner, reverse)?;
                let next = b.insts.len() + 1;
                b.push(if greedy { Inst::Split(top, next) } else { Inst::Split(next, top) });
            }
            None => {
                let split = b.push(Inst::Split(0, 0));
                self.emit(b, inner, reverse)?;
                b.push(Inst::Jump(split));
                let next = b.insts.len();
                b.insts[split] = if greedy { Inst::Split(split + 1, next) } else { Inst::Split(next, split + 1) };
            }
            Some(max) => {
                // Each optional copy is entered only if the one before it was.
                let mut splits = Vec::new();
                for _ in min..max {
                    splits.push(b.push(Inst::Split(0, 0)));
                    self.emit(b, inner, reverse)?;
                }
                let next = b.insts.len();
                for s in splits {
                    b.insts[s] = if greedy { Inst::Split(s + 1, next) } else { Inst::Split(next, s + 1) };
                }
            }
        }
        Ok(())
    }

    /// Compiles a lookaround's body to its own program, and gives its index.
    fn around(&mut self, body: &Node, ahead: bool) -> Result<usize, Error> {
        let mut b = Builder::new(false);
        self.emit(&mut b, body, ahead)?;
        b.push(Inst::Match);
        let mut uses = Vec::new();
        for inst in &b.insts {
            if let Inst::Around { index, .. } = inst {
                uses.push(*index);
            }
        }
        self.size += b.insts.len();
        self.arounds.push(Around { program: b.finish(false), ahead, uses });
        Ok(self.arounds.len() - 1)
    }
}

/// The bytes that a match can start with, or `None` if it can be empty.
fn first_bytes(insts: &[Inst], classes: &[Class]) -> Option<Vec<bool>> {
    let mut bytes = [false; 256];
    let mut seen = vec![false; insts.len()];
    let mut stack = vec![0usize];
    while let Some(pc) = stack.pop() {
        if pc >= insts.len() || seen[pc] {
            continue;
        }
        seen[pc] = true;
        match insts[pc] {
            Inst::Char(c) => {
                let mut buf = [0u8; 4];
                let first = c.encode_utf8(&mut buf).as_bytes()[0];
                bytes[first as usize] = true;
            }
            Inst::Class(k) => classes[k].first_bytes(&mut bytes),
            Inst::Split(a, b) => {
                stack.push(a);
                stack.push(b);
            }
            Inst::Jump(t) => stack.push(t),
            Inst::Save(_) | Inst::Look(_) | Inst::LookClass { .. } | Inst::Around { .. } => stack.push(pc + 1),
            Inst::Match => return None,
        }
    }
    Some(bytes.to_vec())
}

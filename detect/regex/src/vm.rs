//! The Pike VM: a simulation of the program's NFA that keeps one thread per instruction, in
//! priority order, so that it runs in time linear in the text and finds the leftmost-first match.

use std::collections::HashMap;

use crate::compile::{Compiled, Inst, Program};
use crate::dfa::Dfa;
use crate::look::{char_at, class_holds, look_holds, Arounds, SparseSet};

/// A capture slot that holds no position.
pub const NONE: usize = usize::MAX;

/// Memory for searches, reused from one to the next. One cache serves any regex.
pub struct Cache {
    current: Threads,
    next: Threads,
    stack: Vec<Frame>,
    /// The slots of the thread being followed.
    slots: Vec<usize>,
    arounds: Arounds,
    /// Each regex's DFA, by its id, as far as it is built; `None` where it has none.
    pub dfas: HashMap<usize, Option<Dfa>>,
}

impl Cache {
    pub fn new() -> Cache {
        Cache {
            current: Threads::new(),
            next: Threads::new(),
            stack: Vec::new(),
            slots: Vec::new(),
            arounds: Arounds::new(),
            dfas: HashMap::new(),
        }
    }
}

/// The threads at one position: their instructions, and each one's capture slots.
struct Threads {
    set: SparseSet,
    slots: Vec<usize>,
    width: usize,
}

impl Threads {
    fn new() -> Threads {
        Threads { set: SparseSet::new(), slots: Vec::new(), width: 0 }
    }

    fn reset(&mut self, size: usize, width: usize) {
        self.set.reset(size);
        if self.slots.len() < size * width {
            self.slots.resize(size * width, NONE);
        }
        self.width = width;
    }
}

enum Frame {
    Explore(usize),
    Restore(usize, usize),
}

/// What to search for.
pub struct Search {
    pub start: usize,
    /// Whether the match must start at `start`.
    pub anchored: bool,
    /// Whether the match must end at the end of the text.
    pub full: bool,
    /// A position where an empty match is refused, as Python's `finditer` does after one.
    pub forbid_empty_at: Option<usize>,
    /// Whether any match will do, and not only the leftmost-first one.
    pub any: bool,
    /// How many capture slots to fill: 2 for the match alone.
    pub slots: usize,
    /// Whether this text is new to the cache, so that what it knows of lookarounds is stale.
    pub fresh: bool,
    /// The last position where a match may start.
    pub last_start: usize,
}

/// Searches `text`, and on a match fills `out` with its slots.
pub fn search(compiled: &Compiled, text: &str, s: &Search, cache: &mut Cache, out: &mut [usize]) -> bool {
    let program = &compiled.main;
    let bytes = text.as_bytes();
    let len = bytes.len();
    let width = s.slots;
    let size = program.insts.len();
    if s.fresh {
        cache.arounds.reset(compiled.arounds.len());
    }
    cache.current.reset(size, width);
    cache.next.reset(size, width);
    cache.slots.clear();
    cache.slots.resize(width, NONE);
    let anchored = s.anchored || program.anchored;
    let mut matched = false;
    let mut at = s.start;
    loop {
        if !matched && (!anchored || at == s.start) && at <= s.last_start {
            if cache.current.set.len() == 0 && !anchored {
                if let Some(first) = &program.first_bytes {
                    while at < len && !first[bytes[at] as usize] {
                        at += 1;
                    }
                    if at >= len || at > s.last_start {
                        break;
                    }
                }
            }
            for k in 0..width {
                cache.slots[k] = NONE;
            }
            cache.slots[0] = at;
            let vm = Vm { program, compiled, text: bytes };
            vm.follow(&mut cache.current, &mut cache.stack, &mut cache.slots, &mut cache.arounds, 0, at);
        }
        if cache.current.set.len() == 0 {
            break;
        }
        let step = char_at(bytes, at);
        cache.next.set.reset(size);
        let vm = Vm { program, compiled, text: bytes };
        for i in 0..cache.current.set.len() {
            let pc = cache.current.set.get(i);
            let moves = match program.insts[pc] {
                Inst::Match => {
                    let start = cache.current.slots[pc * width];
                    if (s.full && at != len) || (s.forbid_empty_at == Some(at) && start == at) {
                        continue;
                    }
                    out[..width].copy_from_slice(&cache.current.slots[pc * width..pc * width + width]);
                    out[1] = at;
                    matched = true;
                    if s.any {
                        return true;
                    }
                    // Threads of lower priority are cut.
                    break;
                }
                Inst::Char(c) => step.map(|(x, _)| x == c).unwrap_or(false),
                Inst::Class(k) => step.map(|(x, _)| program.classes[k].matches(x)).unwrap_or(false),
                _ => false,
            };
            if let (true, Some((_, n))) = (moves, step) {
                cache.slots.copy_from_slice(&cache.current.slots[pc * width..pc * width + width]);
                vm.follow(&mut cache.next, &mut cache.stack, &mut cache.slots, &mut cache.arounds, pc + 1, at + n);
            }
        }
        let Some((_, n)) = step else { break };
        std::mem::swap(&mut cache.current, &mut cache.next);
        at += n;
    }
    matched
}

struct Vm<'a> {
    program: &'a Program,
    compiled: &'a Compiled,
    text: &'a [u8],
}

impl<'a> Vm<'a> {
    /// Adds the thread at `pc`, and those it leads to without consuming text, in priority order.
    fn follow(
        &self,
        list: &mut Threads,
        stack: &mut Vec<Frame>,
        slots: &mut [usize],
        arounds: &mut Arounds,
        pc: usize,
        at: usize,
    ) {
        let width = list.width;
        stack.push(Frame::Explore(pc));
        while let Some(frame) = stack.pop() {
            let mut pc = match frame {
                Frame::Restore(k, v) => {
                    slots[k] = v;
                    continue;
                }
                Frame::Explore(pc) => pc,
            };
            loop {
                if list.set.contains(pc) {
                    break;
                }
                list.set.insert(pc);
                match self.program.insts[pc] {
                    Inst::Jump(t) => pc = t,
                    Inst::Split(a, b) => {
                        stack.push(Frame::Explore(b));
                        pc = a;
                    }
                    Inst::Save(k) => {
                        if k < width {
                            stack.push(Frame::Restore(k, slots[k]));
                            slots[k] = at;
                        }
                        pc += 1;
                    }
                    Inst::Look(look) => {
                        if !look_holds(look, self.text, at) {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::LookClass { ahead, negated, class } => {
                        if class_holds(&self.program.classes[class], ahead, self.text, at) == negated {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::Around { index, negated } => {
                        if arounds.holds(self.compiled, self.text, index, at) == negated {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::Char(_) | Inst::Class(_) | Inst::Match => {
                        list.slots[pc * width..pc * width + width].copy_from_slice(slots);
                        break;
                    }
                }
            }
        }
    }
}

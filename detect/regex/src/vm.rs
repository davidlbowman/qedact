use std::collections::HashMap;

use crate::compile::{Compiled, Instruction, Program};
use crate::dfa::Dfa;
use crate::look::{assertion_holds, char_at, neighbour_in_class, Lookarounds, SparseSet};

pub const UNSET: usize = usize::MAX;

pub struct Cache {
    current: Threads,
    next: Threads,
    pending: Vec<Frame>,
    followed_slots: Vec<usize>,
    lookarounds: Lookarounds,
    pub dfas_by_regex: HashMap<usize, Option<Dfa>>,
}

impl Cache {
    pub fn new() -> Cache {
        Cache {
            current: Threads::new(),
            next: Threads::new(),
            pending: Vec::new(),
            followed_slots: Vec::new(),
            lookarounds: Lookarounds::new(),
            dfas_by_regex: HashMap::new(),
        }
    }
}

struct Threads {
    instructions: SparseSet,
    slots: Vec<usize>,
    slot_count: usize,
}

impl Threads {
    fn new() -> Threads {
        Threads { instructions: SparseSet::new(), slots: Vec::new(), slot_count: 0 }
    }

    fn reset(&mut self, instruction_count: usize, slot_count: usize) {
        self.instructions.clear_with_capacity(instruction_count);
        if self.slots.len() < instruction_count * slot_count {
            self.slots.resize(instruction_count * slot_count, UNSET);
        }
        self.slot_count = slot_count;
    }

    fn slots_of(&self, instruction: usize) -> &[usize] {
        &self.slots[instruction * self.slot_count..(instruction + 1) * self.slot_count]
    }
}

enum Frame {
    Explore(usize),
    RestoreSlot { slot: usize, value: usize },
}

pub struct Search {
    pub start: usize,
    pub anchored: bool,
    pub must_reach_text_end: bool,
    pub forbid_empty_match_at: Option<usize>,
    pub any_match_will_do: bool,
    pub slot_count: usize,
    pub text_is_new_to_cache: bool,
    pub last_start: usize,
}

impl Search {
    pub fn whole_text(slot_count: usize, any_match_will_do: bool) -> Search {
        Search {
            start: 0,
            anchored: true,
            must_reach_text_end: true,
            forbid_empty_match_at: None,
            any_match_will_do,
            slot_count,
            text_is_new_to_cache: true,
            last_start: usize::MAX,
        }
    }

    pub fn prefix(slot_count: usize) -> Search {
        Search { must_reach_text_end: false, ..Search::whole_text(slot_count, false) }
    }
}

pub fn search(compiled: &Compiled, text: &str, search: &Search, cache: &mut Cache, found: &mut [usize]) -> bool {
    let program = &compiled.main;
    let bytes = text.as_bytes();
    let length = bytes.len();
    let slot_count = search.slot_count;
    let instruction_count = program.instructions.len();
    if search.text_is_new_to_cache {
        cache.lookarounds.forget(compiled.lookarounds.len());
    }
    cache.current.reset(instruction_count, slot_count);
    cache.next.reset(instruction_count, slot_count);
    cache.followed_slots.clear();
    cache.followed_slots.resize(slot_count, UNSET);
    let anchored = search.anchored || program.anchored_at_text_start;
    let machine = PikeVm { program, compiled, text: bytes };
    let mut matched = false;
    let mut at = search.start;
    loop {
        let may_start_thread = !matched && (!anchored || at == search.start) && at <= search.last_start;
        if may_start_thread {
            if cache.current.instructions.is_empty() && !anchored {
                if let Some(first_bytes) = &program.first_bytes_of_nonempty_match {
                    while at < length && !first_bytes[bytes[at] as usize] {
                        at += 1;
                    }
                    if at >= length || at > search.last_start {
                        break;
                    }
                }
            }
            cache.followed_slots.fill(UNSET);
            cache.followed_slots[0] = at;
            machine.add_thread(&mut cache.current, &mut cache.pending, &mut cache.followed_slots, &mut cache.lookarounds, 0, at);
        }
        if cache.current.instructions.is_empty() {
            break;
        }
        let step = char_at(bytes, at);
        cache.next.instructions.clear_with_capacity(instruction_count);
        for position in 0..cache.current.instructions.len() {
            let instruction = cache.current.instructions.get(position);
            let consumes_step = match program.instructions[instruction] {
                Instruction::Match => {
                    let match_start = cache.current.slots_of(instruction)[0];
                    let refused = (search.must_reach_text_end && at != length)
                        || (search.forbid_empty_match_at == Some(at) && match_start == at);
                    if refused {
                        continue;
                    }
                    found[..slot_count].copy_from_slice(cache.current.slots_of(instruction));
                    found[1] = at;
                    matched = true;
                    if search.any_match_will_do {
                        return true;
                    }
                    break;
                }
                Instruction::Char(expected) => step.map(|(character, _)| character == expected).unwrap_or(false),
                Instruction::Class(class) => step.map(|(character, _)| program.classes[class].matches(character)).unwrap_or(false),
                _ => false,
            };
            if let (true, Some((_, step_length))) = (consumes_step, step) {
                cache.followed_slots.copy_from_slice(cache.current.slots_of(instruction));
                machine.add_thread(&mut cache.next, &mut cache.pending, &mut cache.followed_slots, &mut cache.lookarounds, instruction + 1, at + step_length);
            }
        }
        let Some((_, step_length)) = step else { break };
        std::mem::swap(&mut cache.current, &mut cache.next);
        at += step_length;
    }
    matched
}

struct PikeVm<'a> {
    program: &'a Program,
    compiled: &'a Compiled,
    text: &'a [u8],
}

impl<'a> PikeVm<'a> {
    fn add_thread(
        &self,
        threads: &mut Threads,
        pending: &mut Vec<Frame>,
        slots: &mut [usize],
        lookarounds: &mut Lookarounds,
        start: usize,
        at: usize,
    ) {
        let slot_count = threads.slot_count;
        pending.push(Frame::Explore(start));
        while let Some(frame) = pending.pop() {
            let mut instruction = match frame {
                Frame::RestoreSlot { slot, value } => {
                    slots[slot] = value;
                    continue;
                }
                Frame::Explore(instruction) => instruction,
            };
            while !threads.instructions.contains(instruction) {
                threads.instructions.insert(instruction);
                match self.program.instructions[instruction] {
                    Instruction::Jump(target) => instruction = target,
                    Instruction::Split { preferred, other } => {
                        pending.push(Frame::Explore(other));
                        instruction = preferred;
                    }
                    Instruction::SaveSlot(slot) => {
                        if slot < slot_count {
                            pending.push(Frame::RestoreSlot { slot, value: slots[slot] });
                            slots[slot] = at;
                        }
                        instruction += 1;
                    }
                    Instruction::Assertion(assertion) => {
                        if !assertion_holds(assertion, self.text, at) {
                            break;
                        }
                        instruction += 1;
                    }
                    Instruction::NeighbourInClass { ahead, negated, class } => {
                        if neighbour_in_class(&self.program.classes[class], ahead, self.text, at) == negated {
                            break;
                        }
                        instruction += 1;
                    }
                    Instruction::Lookaround { index, negated } => {
                        if lookarounds.holds(self.compiled, self.text, index, at) == negated {
                            break;
                        }
                        instruction += 1;
                    }
                    Instruction::Char(_) | Instruction::Class(_) | Instruction::Match => {
                        threads.slots[instruction * slot_count..(instruction + 1) * slot_count].copy_from_slice(slots);
                        break;
                    }
                }
            }
        }
    }
}

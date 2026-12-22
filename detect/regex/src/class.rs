use matcher::{CharacterClass, PerlClass};

const MAX_SMALL_CLASS_MEMBERS: usize = 4;

pub fn from_ranges(mut ranges: Vec<(char, char)>, perl_classes: Vec<PerlClass>, negated: bool, ignore_case: bool) -> CharacterClass {
    if ignore_case {
        let mut other_cases = Vec::new();
        for &(low, high) in &ranges {
            add_other_case(low, high, 'A', 'Z', &mut other_cases);
            add_other_case(low, high, 'a', 'z', &mut other_cases);
        }
        ranges.extend(other_cases);
    }
    let sorted_disjoint_ranges = sort_and_merge(ranges);
    let mut ascii_members_after_negation = [0u64; 2];
    for code in 0u32..128 {
        let character = char::from_u32(code).unwrap_or('\0');
        let inside = sorted_disjoint_ranges.iter().any(|&(low, high)| low <= character && character <= high)
            || perl_classes.iter().any(|class| class.contains(character));
        if inside != negated {
            ascii_members_after_negation[(code / 64) as usize] |= 1u64 << (code % 64);
        }
    }
    CharacterClass { ascii_members_after_negation, sorted_disjoint_ranges, perl_classes, negated }
}

pub fn of_char(character: char, ignore_case: bool) -> CharacterClass {
    from_ranges(vec![(character, character)], Vec::new(), false, ignore_case)
}

pub fn any(including_newline: bool) -> CharacterClass {
    if including_newline {
        from_ranges(Vec::new(), Vec::new(), true, false)
    } else {
        from_ranges(vec![('\n', '\n')], Vec::new(), true, false)
    }
}

pub fn small_members(class: &CharacterClass) -> Option<Vec<char>> {
    if class.negated || !class.perl_classes.is_empty() {
        return None;
    }
    let mut members = Vec::new();
    for &(low, high) in &class.sorted_disjoint_ranges {
        if (high as u32) - (low as u32) >= MAX_SMALL_CLASS_MEMBERS as u32 || members.len() >= MAX_SMALL_CLASS_MEMBERS {
            return None;
        }
        for code in (low as u32)..=(high as u32) {
            members.push(char::from_u32(code)?);
        }
    }
    if members.len() > MAX_SMALL_CLASS_MEMBERS { None } else { Some(members) }
}

pub fn mark_first_utf8_bytes(class: &CharacterClass, first_bytes: &mut [bool; 256]) {
    for code in 0..128usize {
        if class.has_ascii_member(code as u8) {
            first_bytes[code] = true;
        }
    }
    let reaches_past_ascii = class.negated
        || !class.perl_classes.is_empty()
        || class.sorted_disjoint_ranges.iter().any(|&(_, high)| high as u32 >= 128);
    if reaches_past_ascii {
        for lead_byte in 0xC2..=0xF4usize {
            first_bytes[lead_byte] = true;
        }
    }
}

fn add_other_case(low: char, high: char, letters_from: char, letters_to: char, other_cases: &mut Vec<(char, char)>) {
    let low = (low as u32).max(letters_from as u32);
    let high = (high as u32).min(letters_to as u32);
    if low > high {
        return;
    }
    let swap_case = |code: u32| char::from_u32(code ^ 0x20).unwrap_or('\0');
    other_cases.push((swap_case(low), swap_case(high)));
}

fn sort_and_merge(mut ranges: Vec<(char, char)>) -> Vec<(char, char)> {
    ranges.sort_by(|left, right| left.0.cmp(&right.0));
    let mut merged: Vec<(char, char)> = Vec::new();
    for (low, high) in ranges {
        if let Some(last) = merged.last_mut() {
            if (low as u32) <= (last.1 as u32) + 1 {
                if high > last.1 {
                    last.1 = high;
                }
                continue;
            }
        }
        merged.push((low, high));
    }
    merged
}

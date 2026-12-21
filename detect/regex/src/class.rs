#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PerlClass {
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

impl PerlClass {
    pub fn contains(self, character: char) -> bool {
        match self {
            PerlClass::Digit => is_digit(character),
            PerlClass::NotDigit => !is_digit(character),
            PerlClass::Word => is_word(character),
            PerlClass::NotWord => !is_word(character),
            PerlClass::Space => is_space(character),
            PerlClass::NotSpace => !is_space(character),
        }
    }
}

pub fn is_digit(character: char) -> bool {
    if character.is_ascii() { character.is_ascii_digit() } else { character.is_numeric() }
}

pub fn is_word(character: char) -> bool {
    if character.is_ascii() { character.is_ascii_alphanumeric() || character == '_' } else { character.is_alphanumeric() }
}

pub fn is_space(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | '\u{1c}'..='\u{20}'
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

const MAX_SMALL_CLASS_MEMBERS: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    ascii_members_after_negation: [u64; 2],
    sorted_disjoint_ranges: Vec<(char, char)>,
    perl_classes: Vec<PerlClass>,
    negated: bool,
}

impl Class {
    pub fn new(mut ranges: Vec<(char, char)>, perl_classes: Vec<PerlClass>, negated: bool, ignore_case: bool) -> Class {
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
        Class { ascii_members_after_negation, sorted_disjoint_ranges, perl_classes, negated }
    }

    pub fn of_char(character: char, ignore_case: bool) -> Class {
        Class::new(vec![(character, character)], Vec::new(), false, ignore_case)
    }

    pub fn any(including_newline: bool) -> Class {
        if including_newline {
            Class::new(Vec::new(), Vec::new(), true, false)
        } else {
            Class::new(vec![('\n', '\n')], Vec::new(), true, false)
        }
    }

    pub fn matches(&self, character: char) -> bool {
        let code = character as u32;
        if code < 128 {
            return self.has_ascii_member(code as usize);
        }
        let inside = self.sorted_disjoint_ranges.iter().any(|&(low, high)| low <= character && character <= high)
            || self.perl_classes.iter().any(|class| class.contains(character));
        inside != self.negated
    }

    fn has_ascii_member(&self, code: usize) -> bool {
        self.ascii_members_after_negation[code / 64] >> (code % 64) & 1 == 1
    }

    pub fn small_members(&self) -> Option<Vec<char>> {
        if self.negated || !self.perl_classes.is_empty() {
            return None;
        }
        let mut members = Vec::new();
        for &(low, high) in &self.sorted_disjoint_ranges {
            if (high as u32) - (low as u32) >= MAX_SMALL_CLASS_MEMBERS as u32 || members.len() >= MAX_SMALL_CLASS_MEMBERS {
                return None;
            }
            for code in (low as u32)..=(high as u32) {
                members.push(char::from_u32(code)?);
            }
        }
        if members.len() > MAX_SMALL_CLASS_MEMBERS { None } else { Some(members) }
    }

    pub fn mark_first_utf8_bytes(&self, first_bytes: &mut [bool; 256]) {
        for code in 0..128usize {
            if self.has_ascii_member(code) {
                first_bytes[code] = true;
            }
        }
        let reaches_past_ascii = self.negated
            || !self.perl_classes.is_empty()
            || self.sorted_disjoint_ranges.iter().any(|&(_, high)| high as u32 >= 128);
        if reaches_past_ascii {
            for lead_byte in 0xC2..=0xF4usize {
                first_bytes[lead_byte] = true;
            }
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

//! Sets of characters: what a literal, `.`, `[...]`, `\d`, `\w` and `\s` match.
//!
//! As in Python's `re` on text, `\d`, `\w` and `\s` take in Unicode characters too. Case folding
//! is ASCII's only.

/// One of the escapes `\d \D \w \W \s \S`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Perl {
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

impl Perl {
    pub fn holds(self, c: char) -> bool {
        match self {
            Perl::Digit => is_digit(c),
            Perl::NotDigit => !is_digit(c),
            Perl::Word => is_word(c),
            Perl::NotWord => !is_word(c),
            Perl::Space => is_space(c),
            Perl::NotSpace => !is_space(c),
        }
    }
}

/// `\d`: an ASCII digit, or a numeric character past ASCII.
pub fn is_digit(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { c.is_numeric() }
}

/// `\w`: a letter, a digit or `_`, in any script.
pub fn is_word(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphanumeric() || c == '_' } else { c.is_alphanumeric() }
}

/// `\s`, as Python's `str.isspace` has it.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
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

/// A set of characters. ASCII is looked up in a bitmap; the rest is tested against the ranges
/// and escapes that the set was built from.
#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    /// Bit `c` says whether ASCII character `c` is in the set, after any negation.
    ascii: [u64; 2],
    /// Inclusive ranges, sorted and disjoint, before negation.
    ranges: Vec<(char, char)>,
    perls: Vec<Perl>,
    negated: bool,
}

impl Class {
    /// Builds a set from ranges and escapes. `fold` adds the other case of each ASCII letter.
    pub fn new(mut ranges: Vec<(char, char)>, perls: Vec<Perl>, negated: bool, fold: bool) -> Class {
        if fold {
            let mut extra = Vec::new();
            for &(lo, hi) in &ranges {
                add_other_case(lo, hi, 'A', 'Z', &mut extra);
                add_other_case(lo, hi, 'a', 'z', &mut extra);
            }
            ranges.extend(extra);
        }
        let ranges = normalize(ranges);
        let mut ascii = [0u64; 2];
        for b in 0u32..128 {
            let c = char::from_u32(b).unwrap_or('\0');
            let inside = ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi)
                || perls.iter().any(|p| p.holds(c));
            if inside != negated {
                ascii[(b / 64) as usize] |= 1u64 << (b % 64);
            }
        }
        Class { ascii, ranges, perls, negated }
    }

    /// The set of one character, or of both its cases under `fold`.
    pub fn of_char(c: char, fold: bool) -> Class {
        Class::new(vec![(c, c)], Vec::new(), false, fold)
    }

    /// Every character, or every character but `\n`.
    pub fn any(newline: bool) -> Class {
        if newline {
            Class::new(Vec::new(), Vec::new(), true, false)
        } else {
            Class::new(vec![('\n', '\n')], Vec::new(), true, false)
        }
    }

    pub fn matches(&self, c: char) -> bool {
        let b = c as u32;
        if b < 128 {
            return self.ascii[(b / 64) as usize] >> (b % 64) & 1 == 1;
        }
        let inside = self.ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi)
            || self.perls.iter().any(|p| p.holds(c));
        inside != self.negated
    }

    /// The characters of a small set that holds no escape, in order.
    pub fn members(&self) -> Option<Vec<char>> {
        if self.negated || !self.perls.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for &(lo, hi) in &self.ranges {
            if (hi as u32) - (lo as u32) >= 4 || out.len() >= 4 {
                return None;
            }
            for b in (lo as u32)..=(hi as u32) {
                out.push(char::from_u32(b)?);
            }
        }
        if out.len() > 4 { None } else { Some(out) }
    }

    /// Marks in `bytes` each first byte of the UTF-8 of a member.
    pub fn first_bytes(&self, bytes: &mut [bool; 256]) {
        for b in 0..128usize {
            if self.ascii[b / 64] >> (b % 64) & 1 == 1 {
                bytes[b] = true;
            }
        }
        let wide = self.negated || !self.perls.is_empty() || self.ranges.iter().any(|&(_, hi)| hi as u32 >= 128);
        if wide {
            for b in 0xC2..=0xF4usize {
                bytes[b] = true;
            }
        }
    }
}

/// Adds the part of `lo..=hi` that lies in the letters `from..=to`, in the other case.
fn add_other_case(lo: char, hi: char, from: char, to: char, extra: &mut Vec<(char, char)>) {
    let lo = (lo as u32).max(from as u32);
    let hi = (hi as u32).min(to as u32);
    if lo > hi {
        return;
    }
    let shift = |b: u32| char::from_u32(b ^ 0x20).unwrap_or('\0');
    extra.push((shift(lo), shift(hi)));
}

/// Sorts ranges and merges those that touch.
fn normalize(mut ranges: Vec<(char, char)>) -> Vec<(char, char)> {
    ranges.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(char, char)> = Vec::new();
    for (lo, hi) in ranges {
        if let Some(last) = out.last_mut() {
            if (lo as u32) <= (last.1 as u32) + 1 {
                if hi > last.1 {
                    last.1 = hi;
                }
                continue;
            }
        }
        out.push((lo, hi));
    }
    out
}

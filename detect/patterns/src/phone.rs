//! Presidio's `PhoneRecognizer`: python-phonenumbers' `PhoneNumberMatcher` at leniency `VALID`,
//! run for each of Presidio's default regions (US, GB, DE, FR, IL, IN, CA, BR), every number it
//! finds scored 0.4.
//!
//! This ports the matcher and the parts of libphonenumber it calls ([`parse`]), with the metadata
//! of every region ([`metadata`]). Its candidate regex is matched by hand ([`Phone::candidate_at`]),
//! as the backtracking engine would match it, because its nested bounded repeats are slow in a
//! Pike VM. The eight runs over a text share what does not depend on the region ([`Memo`]), and
//! skip at once what has too few digits to be valid anywhere.
//!
//! What is left out: RFC 3966 `phone-context` (no candidate can hold one), and Unicode digits
//! beyond the common scripts ([`digit_value`]). The matcher's budget of 65535 tries is counted
//! per part tried, as Python counts it, but checked only before each part.

mod metadata;
mod parse;

use std::collections::HashMap;

use regex::Regex;

use crate::recognizer::remove_duplicates;
use crate::Hit;

use metadata::Metadata;
use parse::{Number, Parser, Prepared};

pub const CONTEXT: &[&str] = &["phone", "number", "telephone", "cell", "cellphone", "mobile", "call"];
const SCORE: f64 = 0.4;
const REGIONS: [&str; 8] = ["US", "GB", "DE", "FR", "IL", "IN", "CA", "BR"];
const MAX_TRIES: usize = 65535;

/// libphonenumber's punctuation within numbers, for a regex class.
const VALID_PUNCTUATION: &str = "-x\u{2010}-\u{2015}\u{2212}\u{30FC}\u{FF0D}-\u{FF0F} \u{A0}\u{AD}\u{200B}\u{2060}\u{3000}()\u{FF08}\u{FF09}\u{FF3B}\u{FF3D}.\\[\\]/~\u{2053}\u{223C}\u{FF5E}";

/// The same punctuation, as the case-insensitive candidate regex takes it: with `X`.
fn is_punctuation(c: char) -> bool {
    matches!(
        c,
        '-' | 'x' | 'X' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{30FC}' | '\u{FF0D}'..='\u{FF0F}' | ' ' | '\u{A0}'
            | '\u{AD}' | '\u{200B}' | '\u{2060}' | '\u{3000}' | '(' | ')' | '\u{FF08}' | '\u{FF09}' | '\u{FF3B}'
            | '\u{FF3D}' | '.' | '[' | ']' | '/' | '~' | '\u{2053}' | '\u{223C}' | '\u{FF5E}'
    )
}

/// Characters that may lead a candidate: opening brackets and plus signs.
fn is_lead(c: char) -> bool {
    matches!(c, '(' | '[' | '\u{FF08}' | '\u{FF3B}') || is_plus(c)
}

fn is_plus(c: char) -> bool {
    c == '+' || c == '\u{FF0B}'
}

/// The value of a decimal digit: ASCII, and the digits of the scripts most often met.
fn digit_value(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return c.to_digit(10);
    }
    const ZEROS: [u32; 21] = [
        0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0,
        0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0xFF10,
    ];
    let code = c as u32;
    ZEROS.iter().find(|&&zero| code >= zero && code < zero + 10).map(|&zero| code - zero)
}

/// libphonenumber's extension patterns, for parsing or, with fewer forms, for matching.
fn extension_pattern(for_parsing: bool) -> String {
    let digits = |n: usize| format!(r"(\d{{1,{n}}})");
    let separators = "[ \u{A0}\\t,]*";
    let after_label = "[:\\.\u{FF0E}]?[ \u{A0}\\t,-]*";
    let explicit = "(?:e?xt(?:ensi(?:o\u{301}?|\u{F3}))?n?|\u{FF45}?\u{FF58}\u{FF54}\u{FF4E}?|\u{434}\u{43E}\u{431}|anexo)";
    let ambiguous = "(?:[x\u{FF58}#\u{FF03}~\u{FF5E}]|int|\u{FF49}\u{FF4E}\u{FF54})";
    let mut pattern = format!(
        ";ext={}|{separators}{explicit}{after_label}{}#?|{separators}{ambiguous}{after_label}{}#?|[- ]+{}#",
        digits(20),
        digits(20),
        digits(9),
        digits(6)
    );
    if for_parsing {
        let no_comma = "[ \u{A0}\\t]*";
        pattern.push_str(&format!("|{no_comma}(?:,{{2}}|;){after_label}{}#?|{no_comma}(?:,)+{after_label}{}#?", digits(15), digits(9)));
    }
    pattern
}

fn compile(pattern: &str) -> Regex {
    match Regex::new(pattern) {
        Ok(r) => r,
        Err(e) => panic!("phone pattern {:?} refused: {:?}", pattern, e),
    }
}

/// `_UNWANTED_END_CHAR_PATTERN`: drops what ends the text and is neither a letter, a digit nor `#`.
fn trim_unwanted_end(text: &str) -> &str {
    text.trim_end_matches(|c: char| c == '_' || (c != '#' && !c.is_alphanumeric()))
}

/// `_SECOND_NUMBER_START_PATTERN`: cuts the text before a slash, spaces and `x`, which start a
/// second extension.
fn trim_second_number(text: &str) -> &str {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'/' || b == b'\\' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'x' {
                return &text[..i];
            }
        }
    }
    text
}

/// Whether a neighbouring character rules a candidate out: a Latin letter, `%` or a currency sign.
fn is_bad_neighbour(c: char) -> bool {
    let code = c as u32;
    let latin = matches!(code, 0..=0x24F | 0x1E00..=0x1EFF) && c.is_alphabetic() || (0x300..=0x36F).contains(&code);
    let currency = matches!(
        c,
        '$' | '\u{A2}'..='\u{A5}' | '\u{58F}' | '\u{60B}' | '\u{7FE}' | '\u{7FF}' | '\u{9F2}' | '\u{9F3}' | '\u{9FB}'
            | '\u{AF1}' | '\u{BF9}' | '\u{E3F}' | '\u{17DB}' | '\u{20A0}'..='\u{20C0}' | '\u{A838}' | '\u{FDFC}'
            | '\u{FE69}' | '\u{FF04}' | '\u{FFE0}' | '\u{FFE1}' | '\u{FFE5}' | '\u{FFE6}'
    );
    latin || currency || c == '%'
}

pub struct Phone {
    meta: Metadata,
    parser: Parser,
    extension: Regex,
    brackets: Regex,
    pub_pages: Regex,
    dates: Regex,
    time_stamps: Regex,
    time_stamp_suffix: Regex,
    /// `_INNER_MATCHES`, each with a character that its matches hold.
    inner: Vec<(Regex, fn(char) -> bool)>,
}

/// One run of the matcher over a text, for one region.
struct Scan<'a> {
    phone: &'a Phone,
    text: &'a str,
    region: &'a metadata::Region,
    tries: usize,
    memo: &'a mut Memo,
}

/// What the runs over one text learn that holds for every region, so that each region's run
/// does only its own work. Spans are of the text.
#[derive(Default)]
struct Memo {
    /// The leftmost candidate from a position.
    candidates: HashMap<usize, Option<(usize, usize)>>,
    /// Whether `_extract_match` skips a candidate as a date or time.
    skipped: HashMap<(usize, usize), bool>,
    /// A candidate's checks before parsing, and the region-free part of parsing.
    prepared: HashMap<(usize, usize), Option<Prepared>>,
    /// Whether a number, by its calling code and national number, is valid.
    valid: HashMap<(u32, String), bool>,
    /// The parts of a candidate that `_extract_inner_match` tries, in order.
    parts: HashMap<(usize, usize), Vec<(usize, usize)>>,
}

impl Phone {
    pub fn new() -> Phone {
        let open = r"(\[（［";
        let close = r")\]）］";
        let non = format!("[^{open}{close}]");
        Phone {
            meta: Metadata::new(),
            parser: Parser::new(),
            extension: compile(&format!(r"(?i)\A(?:{})", extension_pattern(false))),
            brackets: compile(&format!(r"(?:[{open}])?(?:{non}+[{close}])?{non}+(?:[{open}]{non}+[{close}]){{0,3}}{non}*")),
            pub_pages: compile(r"\d{1,5}-+\d{1,5}\s{0,4}\(\d{1,4}"),
            dates: compile(r"(?:(?:[0-3]?\d/[01]?\d)|(?:[01]?\d/[0-3]?\d))/(?:[12]\d)?\d{2}"),
            time_stamps: compile(r"[12]\d{3}[-/]?[01]\d[-/]?[0-3]\d +[0-2]\d$"),
            time_stamp_suffix: compile(r"\A:[0-5]\d"),
            inner: vec![
                (compile(r"/+(.*)"), |c| c == '/'),
                (compile(r"(\([^(]*)"), |c| c == '('),
                (compile(r"(?:\s-|-\s)\s*(.+)"), |c| c == '-'),
                (compile("[\u{2012}-\u{2015}\u{FF0D}]\\s*(.+)"), |c| matches!(c, '\u{2012}'..='\u{2015}' | '\u{FF0D}')),
                (compile(r"\.+\s*([^.]+)"), |c| c == '.'),
                (compile(r"\s+(\S+)"), |c| c.is_whitespace() || matches!(c, '\u{1C}'..='\u{1F}')),
            ],
        }
    }

    /// The phone numbers in `text`, as Presidio's `PhoneRecognizer.analyze` finds them.
    pub fn analyze(&self, text: &str, hits: &mut Vec<Hit>) {
        let mut found = Vec::new();
        let mut memo = Memo::default();
        for id in REGIONS {
            let Some(region) = self.meta.region(id) else { continue };
            let mut scan = Scan { phone: self, text, region, tries: MAX_TRIES, memo: &mut memo };
            let mut index = 0;
            while let Some((start, end)) = scan.find(index) {
                found.push(Hit { start, end, entity: "PHONE_NUMBER", score: SCORE, recognizer: "PhoneRecognizer" });
                index = end;
            }
        }
        hits.extend(remove_duplicates(found));
    }

    /// The end of the candidate regex's match at `start`, if it matches there:
    /// `(?:[lead][punct]{0,4}){0,2}\d{1,20}(?:[punct]{0,4}\d{1,20}){0,20}(?:extension)?`.
    fn candidate_at(&self, text: &str, start: usize) -> Option<usize> {
        let mut at = lead(text, start, 2)?;
        at = digits(text, at);
        for _ in 0..20 {
            let after = punctuation(text, at);
            if !starts_with_digit(&text[after..]) {
                break;
            }
            at = digits(text, after);
        }
        let rest = &text[at..];
        if rest.starts_with(may_start_extension) {
            if let Some((_, end)) = self.extension.find_at(rest, 0) {
                at += end;
            }
        }
        Some(at)
    }

    /// The spans of the text that `_extract_inner_match` tries for a candidate, in order: for
    /// each separator, the text before its first match, then the text after each match.
    fn parts(&self, candidate: &str, offset: usize) -> Vec<(usize, usize)> {
        let mut parts = Vec::new();
        let mut add = |start: usize, part: &str| parts.push((offset + start, offset + start + trim_unwanted_end(part).len()));
        for (pattern, held) in &self.inner {
            if !candidate.contains(*held) {
                continue;
            }
            let mut from = 0;
            while let Some(groups) = pattern.captures_at(candidate, from) {
                let (Some((start, _)), Some((a, b))) = (groups[0], groups[1]) else { break };
                if from == 0 {
                    add(0, &candidate[..start]);
                }
                add(a, &candidate[a..b]);
                from = start + 1;
            }
        }
        parts
    }

    /// The leftmost candidate that starts at or after `index`.
    fn search(&self, text: &str, index: usize) -> Option<(usize, usize)> {
        for (i, c) in text[index..].char_indices() {
            if digit_value(c).is_some() || is_lead(c) {
                if let Some(end) = self.candidate_at(text, index + i) {
                    return Some((index + i, end));
                }
            }
        }
        None
    }
}

/// Whether a character can start an extension, as the matching extension pattern has it.
fn may_start_extension(c: char) -> bool {
    matches!(
        c,
        ';' | ' ' | '\u{A0}' | '\t' | ',' | '-' | '#' | '~' | 'e' | 'E' | 'x' | 'X' | 'a' | 'A' | 'i' | 'I' | '\u{FF45}'
            | '\u{FF58}' | '\u{FF54}' | '\u{434}' | '\u{FF03}' | '\u{FF5E}' | '\u{FF49}'
    )
}

/// How many characters could become digits: digits, and letters on a keypad.
fn symbols(text: &str) -> usize {
    text.chars().filter(|&c| c.is_ascii_alphabetic() || digit_value(c).is_some()).count()
}

fn starts_with_digit(text: &str) -> bool {
    text.chars().next().and_then(digit_value).is_some()
}

/// Where the leading brackets and plus signs end, if a digit follows them: up to `left` rounds of
/// a lead character and up to four punctuation characters, tried greedily with backtracking.
fn lead(text: &str, at: usize, left: usize) -> Option<usize> {
    let mut chars = text[at..].chars();
    if left > 0 {
        if let Some(c) = chars.next().filter(|&c| is_lead(c)) {
            let mut ends = vec![at + c.len_utf8()];
            for p in chars.take(4) {
                if !is_punctuation(p) {
                    break;
                }
                let last = ends[ends.len() - 1];
                ends.push(last + p.len_utf8());
            }
            for &end in ends.iter().rev() {
                if let Some(found) = lead(text, end, left - 1) {
                    return Some(found);
                }
            }
        }
    }
    if starts_with_digit(&text[at..]) { Some(at) } else { None }
}

/// Where up to 20 digits from `at` end.
fn digits(text: &str, at: usize) -> usize {
    let mut end = at;
    for c in text[at..].chars().take(20) {
        if digit_value(c).is_none() {
            break;
        }
        end += c.len_utf8();
    }
    end
}

/// Where up to four punctuation characters from `at` end.
fn punctuation(text: &str, at: usize) -> usize {
    let mut end = at;
    for c in text[at..].chars().take(4) {
        if !is_punctuation(c) {
            break;
        }
        end += c.len_utf8();
    }
    end
}

impl<'a> Scan<'a> {
    /// `PhoneNumberMatcher._find`.
    fn find(&mut self, mut index: usize) -> Option<(usize, usize)> {
        while self.tries > 0 {
            let (start, end) = match self.memo.candidates.get(&index) {
                Some(&found) => found?,
                None => {
                    let found = self.phone.search(self.text, index);
                    self.memo.candidates.insert(index, found);
                    found?
                }
            };
            let candidate = trim_second_number(&self.text[start..end]);
            if !candidate.is_empty() {
                if let Some(found) = self.extract_match(candidate, start) {
                    return Some(found);
                }
                self.tries -= 1;
            }
            index = start + candidate.len().max(1);
            while !self.text.is_char_boundary(index) {
                index += 1;
            }
        }
        None
    }

    /// `_extract_match`: skips dates and times, then tries the candidate and parts of it.
    fn extract_match(&mut self, candidate: &str, offset: usize) -> Option<(usize, usize)> {
        // No part of a candidate with too few digits can be valid.
        if symbols(candidate) < self.phone.meta.min_length {
            return None;
        }
        let key = (offset, candidate.len());
        let skipped = match self.memo.skipped.get(&key) {
            Some(&skipped) => skipped,
            None => {
                let skipped = self.is_date_or_time(candidate, offset);
                self.memo.skipped.insert(key, skipped);
                skipped
            }
        };
        if skipped {
            return None;
        }
        if let Some(found) = self.parse_and_verify(candidate, offset) {
            return Some(found);
        }
        self.extract_inner_match(candidate, offset)
    }

    /// Whether a candidate is a slashed date, or a time stamp that the text goes on with.
    fn is_date_or_time(&self, candidate: &str, offset: usize) -> bool {
        let p = self.phone;
        if candidate.contains('/') && p.dates.is_match(candidate) {
            return true;
        }
        candidate.contains(' ')
            && p.time_stamps.is_match(candidate)
            && p.time_stamp_suffix.is_match(&self.text[offset + candidate.len()..])
    }

    /// `_extract_inner_match`: the text before and after each of a few separators.
    fn extract_inner_match(&mut self, candidate: &str, offset: usize) -> Option<(usize, usize)> {
        let key = (offset, candidate.len());
        if !self.memo.parts.contains_key(&key) {
            let parts = self.phone.parts(candidate, offset);
            self.memo.parts.insert(key, parts);
        }
        let parts = self.memo.parts.get(&key).cloned().unwrap_or_default();
        for (start, end) in parts {
            if self.tries == 0 {
                break;
            }
            if let Some(found) = self.parse_and_verify(&self.text[start..end], start) {
                return Some(found);
            }
            self.tries -= 1;
        }
        None
    }

    /// `_parse_and_verify` at leniency `VALID`.
    fn parse_and_verify(&mut self, candidate: &str, offset: usize) -> Option<(usize, usize)> {
        let p = self.phone;
        let key = (offset, candidate.len());
        if !self.memo.prepared.contains_key(&key) {
            let prepared = self.prepare(candidate, offset);
            self.memo.prepared.insert(key, prepared);
        }
        let prepared = self.memo.prepared.get(&key)?.as_ref()?;
        let number = p.parser.finish(&p.meta, prepared, Some(self.region))?;
        let valid_key = (number.country_code, number.national.clone());
        let valid = match self.memo.valid.get(&valid_key) {
            Some(&valid) => valid,
            None => {
                let valid = parse::is_valid(&p.meta, &number);
                self.memo.valid.insert(valid_key, valid);
                valid
            }
        };
        let verified = valid
            && self.only_valid_x(&number, candidate)
            && parse::national_prefix_present_if_required(&p.meta, &number, candidate);
        if verified { Some((offset, offset + candidate.len())) } else { None }
    }

    /// The checks of `_parse_and_verify` before parsing, and the region-free part of parsing.
    fn prepare(&self, candidate: &str, offset: usize) -> Option<Prepared> {
        let p = self.phone;
        // A valid number has at least this many digits, and only digits and letters become them.
        if symbols(candidate) < p.meta.min_length {
            return None;
        }
        let bracketed = candidate.contains(|c| matches!(c, '(' | ')' | '[' | ']' | '\u{FF08}' | '\u{FF09}' | '\u{FF3B}' | '\u{FF3D}'));
        if bracketed && !p.brackets.is_full_match(candidate) {
            return None;
        }
        if candidate.contains('(') && candidate.contains('-') && p.pub_pages.is_match(candidate) {
            return None;
        }
        let leads = candidate.chars().next().map(is_lead).unwrap_or(false);
        if offset > 0 && !leads && self.text[..offset].chars().next_back().map(is_bad_neighbour).unwrap_or(false) {
            return None;
        }
        let end = offset + candidate.len();
        if self.text[end..].chars().next().map(is_bad_neighbour).unwrap_or(false) {
            return None;
        }
        p.parser.prepare(candidate)
    }

    /// `_contains_only_valid_x_chars`: an `x` must lead the extension, and a doubled one the
    /// same number again.
    fn only_valid_x(&self, number: &Number, candidate: &str) -> bool {
        let chars: Vec<(usize, char)> = candidate.char_indices().collect();
        let mut i = 0;
        while i + 1 < chars.len() {
            let (at, c) = chars[i];
            if c == 'x' || c == 'X' {
                let (next_at, next) = chars[i + 1];
                if next == 'x' || next == 'X' {
                    i += 1;
                    if !parse::is_nsn_match(&self.phone.parser, &self.phone.meta, number, &candidate[next_at..]) {
                        return false;
                    }
                } else if Some(parse::digits_only(&candidate[at..])) != number.extension {
                    return false;
                }
            }
            i += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<(usize, usize)> {
        let mut hits = Vec::new();
        Phone::new().analyze(text, &mut hits);
        hits.iter().map(|h| (h.start, h.end)).collect()
    }

    #[test]
    fn compiles_every_region() {
        assert_eq!(Metadata::new().compile_all(), 761);
    }

    #[test]
    fn finds_numbers_as_presidio_does() {
        assert_eq!(spans("call (202) 555-0147 now"), [(5, 19)]);
        assert_eq!(spans("tel 2025550147"), [(4, 14)]);
        assert_eq!(spans("+44 20 7946 0958"), [(0, 16)]);
        assert_eq!(spans("+49 30 901820"), [(0, 13)]);
        assert_eq!(spans("555-0147"), []);
        assert_eq!(spans("at 2024-05-01 12:30:00"), []);
        assert_eq!(spans("dated 12/05/2024"), []);
        assert_eq!(spans("id A2025550147"), []);
    }
}


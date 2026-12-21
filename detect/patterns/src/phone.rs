mod metadata;
mod parse;

use std::collections::HashMap;

use regex::{Regex, Span};

use crate::recognizer::remove_duplicates;
use crate::Hit;

use metadata::{Metadata, Region};
use parse::{Number, Parser, Prepared};

pub const ENTITY: &str = "PHONE_NUMBER";
pub const CONTEXT_WORDS: &[&str] = &["phone", "number", "telephone", "cell", "cellphone", "mobile", "call"];
const RECOGNIZER_NAME: &str = "PhoneRecognizer";
const SCORE: f64 = 0.4;
const REGIONS: [&str; 8] = ["US", "GB", "DE", "FR", "IL", "IN", "CA", "BR"];
const MAX_TRIES: usize = 65535;
const MAX_LEADING_CHARS: usize = 2;
const MAX_PUNCTUATION_RUN: usize = 4;
const MAX_DIGIT_RUN: usize = 20;
const MAX_DIGIT_GROUPS: usize = 20;
const UNICODE_DIGIT_ZEROS: [u32; 21] = [
    0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0, 0xF20,
    0x1040, 0x1090, 0x17E0, 0x1810, 0xFF10,
];

const VALID_PUNCTUATION: &str = "-x\u{2010}-\u{2015}\u{2212}\u{30FC}\u{FF0D}-\u{FF0F} \u{A0}\u{AD}\u{200B}\u{2060}\u{3000}()\u{FF08}\u{FF09}\u{FF3B}\u{FF3D}.\\[\\]/~\u{2053}\u{223C}\u{FF5E}";
const OPENING_BRACKETS: &str = r"(\[（［";
const CLOSING_BRACKETS: &str = r")\]）］";

fn is_punctuation(character: char) -> bool {
    matches!(
        character,
        '-' | 'x' | 'X' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{30FC}' | '\u{FF0D}'..='\u{FF0F}' | ' ' | '\u{A0}'
            | '\u{AD}' | '\u{200B}' | '\u{2060}' | '\u{3000}' | '(' | ')' | '\u{FF08}' | '\u{FF09}' | '\u{FF3B}'
            | '\u{FF3D}' | '.' | '[' | ']' | '/' | '~' | '\u{2053}' | '\u{223C}' | '\u{FF5E}'
    )
}

fn is_bracket(character: char) -> bool {
    matches!(character, '(' | ')' | '[' | ']' | '\u{FF08}' | '\u{FF09}' | '\u{FF3B}' | '\u{FF3D}')
}

fn is_leading_char(character: char) -> bool {
    matches!(character, '(' | '[' | '\u{FF08}' | '\u{FF3B}') || is_plus(character)
}

fn is_plus(character: char) -> bool {
    character == '+' || character == '\u{FF0B}'
}

fn digit_value(character: char) -> Option<u32> {
    if character.is_ascii_digit() {
        return character.to_digit(10);
    }
    let code = character as u32;
    UNICODE_DIGIT_ZEROS.iter().find(|&&zero| code >= zero && code < zero + 10).map(|&zero| code - zero)
}

fn extension_pattern(for_parsing: bool) -> String {
    let digits = |max: usize| format!(r"(\d{{1,{max}}})");
    let separators = "[ \u{A0}\\t,]*";
    let after_label = "[:\\.\u{FF0E}]?[ \u{A0}\\t,-]*";
    let explicit_label = "(?:e?xt(?:ensi(?:o\u{301}?|\u{F3}))?n?|\u{FF45}?\u{FF58}\u{FF54}\u{FF4E}?|\u{434}\u{43E}\u{431}|anexo)";
    let ambiguous_label = "(?:[x\u{FF58}#\u{FF03}~\u{FF5E}]|int|\u{FF49}\u{FF4E}\u{FF54})";
    let mut pattern = format!(
        ";ext={}|{separators}{explicit_label}{after_label}{}#?|{separators}{ambiguous_label}{after_label}{}#?|[- ]+{}#",
        digits(20),
        digits(20),
        digits(9),
        digits(6)
    );
    if for_parsing {
        let separators_without_comma = "[ \u{A0}\\t]*";
        pattern.push_str(&format!(
            "|{separators_without_comma}(?:,{{2}}|;){after_label}{}#?|{separators_without_comma}(?:,)+{after_label}{}#?",
            digits(15),
            digits(9)
        ));
    }
    pattern
}

fn compile(pattern: &str) -> Regex {
    match Regex::new(pattern) {
        Ok(compiled) => compiled,
        Err(error) => panic!("phone pattern {:?} refused: {:?}", pattern, error),
    }
}

fn trim_unwanted_end(text: &str) -> &str {
    text.trim_end_matches(|character: char| character == '_' || (character != '#' && !character.is_alphanumeric()))
}

fn trim_second_number(text: &str) -> &str {
    let bytes = text.as_bytes();
    for (slash, &byte) in bytes.iter().enumerate() {
        if byte != b'/' && byte != b'\\' {
            continue;
        }
        let after_spaces = bytes[slash + 1..].iter().position(|&next| next != b' ').map(|skipped| slash + 1 + skipped);
        if after_spaces.map(|at| bytes[at] == b'x').unwrap_or(false) {
            return &text[..slash];
        }
    }
    text
}

fn is_bad_neighbour(character: char) -> bool {
    let code = character as u32;
    let is_latin_letter_or_mark =
        matches!(code, 0..=0x24F | 0x1E00..=0x1EFF) && character.is_alphabetic() || (0x300..=0x36F).contains(&code);
    let is_currency = matches!(
        character,
        '$' | '\u{A2}'..='\u{A5}' | '\u{58F}' | '\u{60B}' | '\u{7FE}' | '\u{7FF}' | '\u{9F2}' | '\u{9F3}' | '\u{9FB}'
            | '\u{AF1}' | '\u{BF9}' | '\u{E3F}' | '\u{17DB}' | '\u{20A0}'..='\u{20C0}' | '\u{A838}' | '\u{FDFC}'
            | '\u{FE69}' | '\u{FF04}' | '\u{FFE0}' | '\u{FFE1}' | '\u{FFE5}' | '\u{FFE6}'
    );
    is_latin_letter_or_mark || is_currency || character == '%'
}

fn may_start_extension(character: char) -> bool {
    matches!(
        character,
        ';' | ' ' | '\u{A0}' | '\t' | ',' | '-' | '#' | '~' | 'e' | 'E' | 'x' | 'X' | 'a' | 'A' | 'i' | 'I' | '\u{FF45}'
            | '\u{FF58}' | '\u{FF54}' | '\u{434}' | '\u{FF03}' | '\u{FF5E}' | '\u{FF49}'
    )
}

fn letter_and_digit_count(text: &str) -> usize {
    text.chars().filter(|&character| character.is_ascii_alphabetic() || digit_value(character).is_some()).count()
}

fn starts_with_digit(text: &str) -> bool {
    text.chars().next().and_then(digit_value).is_some()
}

fn end_of_run(text: &str, at: usize, max_chars: usize, belongs: impl Fn(char) -> bool) -> usize {
    text[at..].chars().take(max_chars).take_while(|&character| belongs(character)).map(char::len_utf8).sum::<usize>() + at
}

fn skip_leading_chars(text: &str, at: usize, leading_chars_left: usize) -> Option<usize> {
    let mut chars = text[at..].chars();
    if leading_chars_left > 0 {
        if let Some(leading) = chars.next().filter(|&character| is_leading_char(character)) {
            let mut ends = vec![at + leading.len_utf8()];
            for punctuation in chars.take(MAX_PUNCTUATION_RUN).take_while(|&character| is_punctuation(character)) {
                let last = ends[ends.len() - 1];
                ends.push(last + punctuation.len_utf8());
            }
            for &end in ends.iter().rev() {
                if let Some(found) = skip_leading_chars(text, end, leading_chars_left - 1) {
                    return Some(found);
                }
            }
        }
    }
    if starts_with_digit(&text[at..]) { Some(at) } else { None }
}

pub struct PhoneRecognizer {
    metadata: Metadata,
    parser: Parser,
    extension_at_start: Regex,
    balanced_brackets: Regex,
    publication_pages: Regex,
    slash_dates: Regex,
    time_stamps: Regex,
    time_stamp_seconds: Regex,
    inner_number_splitters: Vec<(Regex, fn(char) -> bool)>,
}

impl PhoneRecognizer {
    pub fn new() -> PhoneRecognizer {
        let not_bracket = format!("[^{OPENING_BRACKETS}{CLOSING_BRACKETS}]");
        let (open, close) = (OPENING_BRACKETS, CLOSING_BRACKETS);
        PhoneRecognizer {
            metadata: Metadata::new(),
            parser: Parser::new(),
            extension_at_start: compile(&format!(r"(?i)\A(?:{})", extension_pattern(false))),
            balanced_brackets: compile(&format!(
                r"(?:[{open}])?(?:{not_bracket}+[{close}])?{not_bracket}+(?:[{open}]{not_bracket}+[{close}]){{0,3}}{not_bracket}*"
            )),
            publication_pages: compile(r"\d{1,5}-+\d{1,5}\s{0,4}\(\d{1,4}"),
            slash_dates: compile(r"(?:(?:[0-3]?\d/[01]?\d)|(?:[01]?\d/[0-3]?\d))/(?:[12]\d)?\d{2}"),
            time_stamps: compile(r"[12]\d{3}[-/]?[01]\d[-/]?[0-3]\d +[0-2]\d$"),
            time_stamp_seconds: compile(r"\A:[0-5]\d"),
            inner_number_splitters: vec![
                (compile(r"/+(.*)"), |character| character == '/'),
                (compile(r"(\([^(]*)"), |character| character == '('),
                (compile(r"(?:\s-|-\s)\s*(.+)"), |character| character == '-'),
                (compile("[\u{2012}-\u{2015}\u{FF0D}]\\s*(.+)"), |character| {
                    matches!(character, '\u{2012}'..='\u{2015}' | '\u{FF0D}')
                }),
                (compile(r"\.+\s*([^.]+)"), |character| character == '.'),
                (compile(r"\s+(\S+)"), |character| character.is_whitespace() || matches!(character, '\u{1C}'..='\u{1F}')),
            ],
        }
    }

    pub fn analyze(&self, text: &str, hits: &mut Vec<Hit>) {
        let mut found = Vec::new();
        let mut memo = ScanMemo::default();
        for region_id in REGIONS {
            let Some(region) = self.metadata.region(region_id) else { continue };
            let mut scan = RegionScan { phone: self, text, region, tries_left: MAX_TRIES, memo: &mut memo };
            let mut from = 0;
            while let Some((start, end)) = scan.find_from(from) {
                found.push(Hit { start, end, entity: ENTITY, score: SCORE, recognizer: RECOGNIZER_NAME });
                from = end;
            }
        }
        hits.extend(remove_duplicates(found));
    }

    fn candidate_end(&self, text: &str, start: usize) -> Option<usize> {
        let mut at = skip_leading_chars(text, start, MAX_LEADING_CHARS)?;
        at = end_of_run(text, at, MAX_DIGIT_RUN, |character| digit_value(character).is_some());
        for _ in 0..MAX_DIGIT_GROUPS {
            let after_punctuation = end_of_run(text, at, MAX_PUNCTUATION_RUN, is_punctuation);
            if !starts_with_digit(&text[after_punctuation..]) {
                break;
            }
            at = end_of_run(text, after_punctuation, MAX_DIGIT_RUN, |character| digit_value(character).is_some());
        }
        let rest = &text[at..];
        if rest.starts_with(may_start_extension) {
            if let Some((_, extension_end)) = self.extension_at_start.find_at(rest, 0) {
                at += extension_end;
            }
        }
        Some(at)
    }

    fn inner_numbers(&self, candidate: &str, offset: usize) -> Vec<Span> {
        let mut inner_numbers = Vec::new();
        let mut add = |start: usize, part: &str| {
            inner_numbers.push((offset + start, offset + start + trim_unwanted_end(part).len()))
        };
        for (splitter, is_split_char) in &self.inner_number_splitters {
            if !candidate.contains(*is_split_char) {
                continue;
            }
            let mut from = 0;
            while let Some(groups) = splitter.captures_at(candidate, from) {
                let (Some((split_start, _)), Some((inner_start, inner_end))) = (groups[0], groups[1]) else { break };
                if from == 0 {
                    add(0, &candidate[..split_start]);
                }
                add(inner_start, &candidate[inner_start..inner_end]);
                from = split_start + 1;
            }
        }
        inner_numbers
    }

    fn next_candidate(&self, text: &str, from: usize) -> Option<Span> {
        for (offset, character) in text[from..].char_indices() {
            if digit_value(character).is_some() || is_leading_char(character) {
                if let Some(end) = self.candidate_end(text, from + offset) {
                    return Some((from + offset, end));
                }
            }
        }
        None
    }
}

type CandidateKey = (usize, usize);

#[derive(Default)]
struct ScanMemo {
    next_candidate: HashMap<usize, Option<Span>>,
    is_date_or_time: HashMap<CandidateKey, bool>,
    prepared: HashMap<CandidateKey, Option<Prepared>>,
    is_valid: HashMap<(u32, String), bool>,
    inner_numbers: HashMap<CandidateKey, Vec<Span>>,
}

struct RegionScan<'a> {
    phone: &'a PhoneRecognizer,
    text: &'a str,
    region: &'a Region,
    tries_left: usize,
    memo: &'a mut ScanMemo,
}

impl<'a> RegionScan<'a> {
    fn find_from(&mut self, mut from: usize) -> Option<Span> {
        while self.tries_left > 0 {
            let (start, end) = match self.memo.next_candidate.get(&from) {
                Some(&memoized) => memoized?,
                None => {
                    let found = self.phone.next_candidate(self.text, from);
                    self.memo.next_candidate.insert(from, found);
                    found?
                }
            };
            let candidate = trim_second_number(&self.text[start..end]);
            if !candidate.is_empty() {
                if let Some(found) = self.extract_match(candidate, start) {
                    return Some(found);
                }
                self.tries_left -= 1;
            }
            from = start + candidate.len().max(1);
            while !self.text.is_char_boundary(from) {
                from += 1;
            }
        }
        None
    }

    fn extract_match(&mut self, candidate: &str, offset: usize) -> Option<Span> {
        if letter_and_digit_count(candidate) < self.phone.metadata.min_length {
            return None;
        }
        let key = (offset, candidate.len());
        let is_date_or_time = match self.memo.is_date_or_time.get(&key) {
            Some(&memoized) => memoized,
            None => {
                let is_date_or_time = self.is_date_or_time(candidate, offset);
                self.memo.is_date_or_time.insert(key, is_date_or_time);
                is_date_or_time
            }
        };
        if is_date_or_time {
            return None;
        }
        if let Some(found) = self.parse_and_verify(candidate, offset) {
            return Some(found);
        }
        self.extract_inner_match(candidate, offset)
    }

    fn is_date_or_time(&self, candidate: &str, offset: usize) -> bool {
        let phone = self.phone;
        if candidate.contains('/') && phone.slash_dates.is_match(candidate) {
            return true;
        }
        candidate.contains(' ')
            && phone.time_stamps.is_match(candidate)
            && phone.time_stamp_seconds.is_match(&self.text[offset + candidate.len()..])
    }

    fn extract_inner_match(&mut self, candidate: &str, offset: usize) -> Option<Span> {
        let key = (offset, candidate.len());
        if !self.memo.inner_numbers.contains_key(&key) {
            let inner_numbers = self.phone.inner_numbers(candidate, offset);
            self.memo.inner_numbers.insert(key, inner_numbers);
        }
        let inner_numbers = self.memo.inner_numbers.get(&key).cloned().unwrap_or_default();
        for (start, end) in inner_numbers {
            if self.tries_left == 0 {
                break;
            }
            if let Some(found) = self.parse_and_verify(&self.text[start..end], start) {
                return Some(found);
            }
            self.tries_left -= 1;
        }
        None
    }

    fn parse_and_verify(&mut self, candidate: &str, offset: usize) -> Option<Span> {
        let phone = self.phone;
        let key = (offset, candidate.len());
        if !self.memo.prepared.contains_key(&key) {
            let prepared = self.prepare(candidate, offset);
            self.memo.prepared.insert(key, prepared);
        }
        let prepared = self.memo.prepared.get(&key)?.as_ref()?;
        let number = phone.parser.finish(&phone.metadata, prepared, Some(self.region))?;
        let validity_key = (number.country_code, number.national.clone());
        let is_valid = match self.memo.is_valid.get(&validity_key) {
            Some(&memoized) => memoized,
            None => {
                let is_valid = parse::is_valid(&phone.metadata, &number);
                self.memo.is_valid.insert(validity_key, is_valid);
                is_valid
            }
        };
        let verified = is_valid
            && self.every_x_is_a_valid_separator(&number, candidate)
            && parse::national_prefix_present_if_required(&phone.metadata, &number, candidate);
        if verified { Some((offset, offset + candidate.len())) } else { None }
    }

    fn prepare(&self, candidate: &str, offset: usize) -> Option<Prepared> {
        let phone = self.phone;
        if letter_and_digit_count(candidate) < phone.metadata.min_length {
            return None;
        }
        if candidate.contains(is_bracket) && !phone.balanced_brackets.is_full_match(candidate) {
            return None;
        }
        if candidate.contains('(') && candidate.contains('-') && phone.publication_pages.is_match(candidate) {
            return None;
        }
        let starts_with_leading_char = candidate.chars().next().map(is_leading_char).unwrap_or(false);
        let follows_bad_neighbour = self.text[..offset].chars().next_back().map(is_bad_neighbour).unwrap_or(false);
        if offset > 0 && !starts_with_leading_char && follows_bad_neighbour {
            return None;
        }
        let end = offset + candidate.len();
        if self.text[end..].chars().next().map(is_bad_neighbour).unwrap_or(false) {
            return None;
        }
        phone.parser.prepare(candidate)
    }

    fn every_x_is_a_valid_separator(&self, number: &Number, candidate: &str) -> bool {
        let chars: Vec<(usize, char)> = candidate.char_indices().collect();
        let is_x = |character: char| character == 'x' || character == 'X';
        let mut index = 0;
        while index + 1 < chars.len() {
            let (offset, character) = chars[index];
            if is_x(character) {
                let (next_offset, next) = chars[index + 1];
                if is_x(next) {
                    index += 1;
                    let second_number = &candidate[next_offset..];
                    if !parse::is_same_national_number(&self.phone.parser, &self.phone.metadata, number, second_number) {
                        return false;
                    }
                } else if Some(parse::digits_only(&candidate[offset..])) != number.extension {
                    return false;
                }
            }
            index += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<Span> {
        let mut hits = Vec::new();
        PhoneRecognizer::new().analyze(text, &mut hits);
        hits.iter().map(|hit| (hit.start, hit.end)).collect()
    }

    #[test]
    fn compiles_every_region_of_libphonenumber() {
        assert_eq!(Metadata::new().format_count_after_compiling_every_region(), 761);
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

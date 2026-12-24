use std::collections::HashSet;

use regex::{is_space, Regex};

use crate::Hit;

const CONTEXT_SCORE_BOOST: f64 = 0.35;
const MIN_SCORE_WITH_CONTEXT: f64 = 0.4;
const KEYWORDS_BEFORE_HIT: usize = 6;
const KEYWORDS_AFTER_HIT: usize = 1;

const STOP_WORDS: &str = include_str!("stop_words.txt");

pub fn stop_words() -> impl Iterator<Item = &'static str> {
    STOP_WORDS.lines()
}

const SPACY_URL_PATTERN: &str = r"(?:(?:[\w\+\-\.]{2,})://)?(?:\S+(?::\S*)?@)?(?:(?!(?:10|127)(?:\.\d{1,3}){3})(?!(?:169\.254|192\.168)(?:\.\d{1,3}){2})(?!172\.(?:1[6-9]|2\d|3[0-1])(?:\.\d{1,3}){2})(?:[1-9]\d?|1\d\d|2[01]\d|22[0-3])(?:\.(?:1?\d{1,2}|2[0-4]\d|25[0-5])){2}(?:\.(?:[1-9]\d?|1\d\d|2[0-4]\d|25[0-4]))|(?:(?:[A-Za-z0-9\u00a1-\uffff][A-Za-z0-9\u00a1-\uffff_-]{0,62})?[A-Za-z0-9\u00a1-\uffff]\.)+(?:[a-z\u00df-\u00f6\u00f8-\u00ff]{2,63}))(?::\d{2,5})?(?:[/?#]\S*)?";

pub struct ContextEnhancer {
    spacy_url: Regex,
    stop_words: HashSet<&'static str>,
}

pub struct Token {
    pub start: usize,
    pub end: usize,
    pub lemma: String,
}

impl ContextEnhancer {
    pub fn new() -> ContextEnhancer {
        ContextEnhancer { spacy_url: Regex::built_in(SPACY_URL_PATTERN), stop_words: STOP_WORDS.lines().collect() }
    }

    pub fn enhance(&self, text: &str, hits: &mut [Hit], context_words_of_hits: &[&[String]]) {
        if context_words_of_hits.iter().take(hits.len()).all(|context_words| context_words.is_empty()) {
            return;
        }
        let tokens = self.tokens(text);
        let are_in_order = tokens.iter().all(|token| token.start < token.end) && tokens.windows(2).all(|pair| pair[0].end <= pair[1].start);
        let first_ending_after = |start: usize| {
            if are_in_order {
                Some(tokens.partition_point(|token| token.end <= start)).filter(|&index| index < tokens.len())
            } else {
                tokens.iter().position(|token| token.start == start || start < token.end)
            }
        };
        let keywords: HashSet<&str> = tokens
            .iter()
            .map(|token| token.lemma.as_str())
            .filter(|lemma| !self.stop_words.contains(lemma) && !lemma.chars().all(is_punctuation) && *lemma != "be")
            .flat_map(|lemma| lemma.split(':'))
            .collect();
        let is_keyword = |token: &&Token| keywords.contains(token.lemma.as_str());
        for (hit, context_words) in hits.iter_mut().zip(context_words_of_hits.iter()) {
            let Some(hit_token) = first_ending_after(hit.start) else { continue };
            let before = tokens[..=hit_token].iter().rev().filter(is_keyword).take(KEYWORDS_BEFORE_HIT);
            let after = tokens[hit_token..].iter().filter(is_keyword).take(KEYWORDS_AFTER_HIT);
            let nearby_keywords: Vec<&str> = before.chain(after).map(|token| token.lemma.as_str()).collect();
            let has_context_word = context_words.iter().any(|word| nearby_keywords.iter().any(|keyword| keyword.contains(word.as_str())));
            if has_context_word {
                hit.score = (hit.score + CONTEXT_SCORE_BOOST).max(MIN_SCORE_WITH_CONTEXT).min(1.0);
            }
        }
    }

    pub fn forms_to_match(&self, context_word: &str) -> Vec<String> {
        let written = context_word.to_lowercase();
        let lemma = self.lemma(context_word);
        if lemma == written { vec![written] } else { vec![written, lemma] }
    }

    pub fn tokens(&self, text: &str) -> Vec<Token> {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut run_start = 0;
        let mut in_space = text.chars().next().is_some_and(is_space);
        for (at, character) in text.char_indices() {
            if is_space(character) == in_space {
                continue;
            }
            if run_start < at {
                self.push_run(text, run_start, at, in_space, &mut spans);
            }
            run_start = if character == ' ' { at + 1 } else { at };
            in_space = !in_space;
        }
        if run_start < text.len() {
            self.push_run(text, run_start, text.len(), in_space, &mut spans);
        }
        spans
            .into_iter()
            .map(|(start, end)| Token { start, end, lemma: self.lemma(&text[start..end]) })
            .collect()
    }

    fn push_run(&self, text: &str, start: usize, end: usize, is_space_run: bool, spans: &mut Vec<(usize, usize)>) {
        if is_space_run {
            spans.push((start, end));
        } else {
            self.split_word(text, start, end, spans);
        }
    }

    fn split_word(&self, text: &str, mut start: usize, mut end: usize, spans: &mut Vec<(usize, usize)>) {
        let mut suffixes: Vec<(usize, usize)> = Vec::new();
        loop {
            let word = &text[start..end];
            if word.is_empty() {
                break;
            }
            let prefix_length = prefix_length_of(word);
            let suffix_length = suffix_length_of(&word[prefix_length..]);
            if prefix_length > 0 && suffix_length > 0 && prefix_length + suffix_length <= word.len() {
                spans.push((start, start + prefix_length));
                suffixes.push((end - suffix_length, end));
                start += prefix_length;
                end -= suffix_length;
            } else if prefix_length > 0 {
                spans.push((start, start + prefix_length));
                start += prefix_length;
            } else if suffix_length > 0 {
                suffixes.push((end - suffix_length, end));
                end -= suffix_length;
            } else {
                break;
            }
        }
        if start < end {
            self.split_infixes(text, start, end, spans);
        }
        spans.extend(suffixes.into_iter().rev());
    }

    fn split_infixes(&self, text: &str, start: usize, end: usize, spans: &mut Vec<(usize, usize)>) {
        let word = &text[start..end];
        let infixes = infix_spans(word);
        if infixes.is_empty() || (word.contains('.') && self.spacy_url.is_full_match(word)) {
            push_splitting_contraction(word, start, spans);
            return;
        }
        let mut piece_start = 0;
        for (infix_start, infix_end) in infixes {
            if infix_start == 0 {
                continue;
            }
            if infix_start != piece_start {
                spans.push((start + piece_start, start + infix_start));
            }
            spans.push((start + infix_start, start + infix_end));
            piece_start = infix_end;
        }
        if piece_start < word.len() {
            spans.push((start + piece_start, end));
        }
    }

    fn lemma(&self, token: &str) -> String {
        let mut lower = token.to_lowercase();
        let length = lower.len();
        if self.stop_words.contains(lower.as_str()) || !lower.is_ascii() || length < 4 {
            let is_form_of_be = matches!(lower.as_str(), "is" | "are" | "was" | "were" | "am" | "been" | "being");
            return if is_form_of_be { "be".to_string() } else { lower };
        }
        let is_all_letters = lower.bytes().all(|byte| byte.is_ascii_alphabetic());
        if is_all_letters && lower.ends_with("ing") && length > 5 {
            lower.truncate(length - 3);
            return lower;
        }
        if is_all_letters && lower.ends_with("ies") && length > 4 {
            lower.truncate(length - 3);
            lower.push('y');
            return lower;
        }
        if lower.ends_with('s') && !lower.ends_with("ss") && !lower.ends_with("us") && !lower.ends_with("is") {
            lower.truncate(length - 1);
        }
        lower
    }
}

fn push_splitting_contraction(word: &str, start: usize, spans: &mut Vec<(usize, usize)>) {
    for ending in ["n't", "n’t", "'re", "'ve", "'ll", "'d", "'m", "’re", "’ve", "’ll", "’d", "’m"] {
        let stem_length = word.len().saturating_sub(ending.len());
        let is_contraction = word.len() > ending.len()
            && word.as_bytes()[stem_length..].eq_ignore_ascii_case(ending.as_bytes())
            && word[..stem_length].chars().all(char::is_alphabetic);
        if is_contraction {
            let cut = start + word.len() - ending.len();
            spans.push((start, cut));
            spans.push((cut, start + word.len()));
            return;
        }
    }
    spans.push((start, start + word.len()));
}

fn is_punctuation(character: char) -> bool {
    matches!(
        character,
        '!'..='#' | '%'..='*' | ','..='/' | ':' | ';' | '?' | '@' | '['..=']' | '_' | '{' | '}'
            | '¡' | '§' | '«' | '¶' | '·' | '»' | '¿' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{2043}'
            | '\u{2045}'..='\u{2051}' | '\u{2053}'..='\u{205e}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}'
    )
}

const QUOTES: &[char] = &['\'', '"', '”', '“', '`', '‘', '´', '’', '‚', ',', '„', '»', '«'];

const AFFIXES: &[char] = &[
    '…', ',', ':', ';', '!', '?', '¿', '¡', '(', ')', '[', ']', '{', '}', '<', '>', '_', '#', '*', '&', '\'', '"', '”',
    '“', '`', '‘', '´', '’', '‚', '„', '»', '«', '。', '？', '！', '，', '、', '；', '：', '～', '·',
];

const CURRENCIES: &[&str] = &["US$", "C$", "A$", "$", "£", "€", "¥", "฿", "₽", "₹", "₩", "₪", "₫", "₱", "₺", "₿"];

const UNITS: &[&str] = &[
    "km", "km²", "km³", "m", "m²", "m³", "dm", "dm²", "dm³", "cm", "cm²", "cm³", "mm", "mm²", "mm³", "ha", "µm", "nm", "yd",
    "in", "ft", "kg", "g", "mg", "µg", "t", "lb", "oz", "m/s", "km/h", "kmh", "mph", "hPa", "Pa", "mbar", "mb", "MB", "kb",
    "KB", "gb", "GB", "tb", "TB", "T", "G", "M", "K", "%",
];

const DASHES: [char; 2] = ['—', '–'];
const LONGEST_SUFFIX_BYTES: usize = 8;
const ASCII_PUNCTUATION: &[u8] = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

fn is_icon_symbol(character: char) -> bool {
    matches!(
        character,
        '¦' | '©'
            | '®'
            | '°'
            | '\u{2100}'..='\u{214f}'
            | '\u{2190}'..='\u{21ff}'
            | '\u{2300}'..='\u{23ff}'
            | '\u{2500}'..='\u{27bf}'
            | '\u{2b00}'..='\u{2bff}'
            | '\u{1f000}'..='\u{1faff}'
    )
}

fn is_single_char_affix(character: char) -> bool {
    AFFIXES.contains(&character) || DASHES.contains(&character) || is_icon_symbol(character)
}

fn prefix_length_of(word: &str) -> usize {
    let Some(first) = word.chars().next() else { return 0 };
    if word.starts_with("..") {
        return word.len() - word.trim_start_matches('.').len();
    }
    if first == '+' {
        let signs_a_number = word[1..].chars().next().is_some_and(|next| next.is_ascii_digit());
        return if signs_a_number { 0 } else { 1 };
    }
    if matches!(first, '§' | '%' | '=') || is_single_char_affix(first) {
        return first.len_utf8();
    }
    CURRENCIES.iter().find(|currency| word.starts_with(*currency)).map(|currency| currency.len()).unwrap_or(0)
}

fn suffix_length_of(word: &str) -> usize {
    if word.ends_with("..") {
        return word.len() - word.trim_end_matches('.').len();
    }
    let mut earliest = word.len().saturating_sub(LONGEST_SUFFIX_BYTES);
    while !word.is_char_boundary(earliest) {
        earliest += 1;
    }
    for (offset, _) in word[earliest..].char_indices() {
        if is_suffix_at(word, earliest + offset) {
            return word.len() - earliest - offset;
        }
    }
    0
}

fn is_suffix_at(word: &str, at: usize) -> bool {
    let tail = &word[at..];
    let before = word[..at].chars().next_back();
    let mut tail_chars = tail.chars();
    if let (Some(only), None) = (tail_chars.next(), tail_chars.next()) {
        if is_single_char_affix(only) {
            return true;
        }
    }
    if matches!(tail, "'s" | "'S" | "’s" | "’S") {
        return true;
    }
    let follows_digit = before.is_some_and(|previous| previous.is_ascii_digit());
    if follows_digit && (tail == "+" || CURRENCIES.contains(&tail) || UNITS.contains(&tail)) {
        return true;
    }
    tail == "." && is_sentence_final_period(word, at)
}

fn is_sentence_final_period(word: &str, period: usize) -> bool {
    let mut preceding = word[..period].chars().rev();
    let (last, second_last) = (preceding.next(), preceding.next());
    let Some(last) = last else { return false };
    let ends_a_word = last.is_ascii_digit()
        || last.is_lowercase()
        || matches!(last, '%' | '²' | '-' | '+' | '(' | '?' | ':' | ')')
        || is_punctuation(last)
        || QUOTES.contains(&last);
    let ends_an_acronym = last.is_uppercase() && second_last.is_some_and(char::is_uppercase);
    let ends_a_temperature = matches!(last, 'C' | 'c' | 'F' | 'f' | 'K' | 'k') && second_last == Some('°');
    ends_a_word || ends_an_acronym || ends_a_temperature
}

fn infix_spans(word: &str) -> Vec<(usize, usize)> {
    if word.bytes().all(|byte| byte.is_ascii() && !ASCII_PUNCTUATION.contains(&byte)) {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = word.char_indices().collect();
    let byte_offset_of = |index: usize| chars.get(index).map(|&(offset, _)| offset).unwrap_or(word.len());
    let is_letter = |character: Option<char>| character.is_some_and(char::is_alphabetic);
    let is_letter_or_digit =
        |character: Option<char>| character.is_some_and(|known| known.is_alphabetic() || known.is_ascii_digit());
    let is_digit = |character: Option<char>| character.is_some_and(|known| known.is_ascii_digit());
    let mut infixes = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let (offset, character) = chars[index];
        let previous = if index > 0 { Some(chars[index - 1].1) } else { None };
        let next = chars.get(index + 1).map(|&(_, following)| following);
        if character == '.' && next == Some('.') {
            let mut run_end = index;
            while run_end < chars.len() && chars[run_end].1 == '.' {
                run_end += 1;
            }
            infixes.push((offset, byte_offset_of(run_end)));
            index = run_end;
            continue;
        }
        let is_infix = character == '…'
            || is_icon_symbol(character)
            || (is_digit(previous) && matches!(character, '+' | '-' | '*' | '^') && (is_digit(next) || next == Some('-')))
            || (character == '.'
                && previous.is_some_and(|before| before.is_lowercase() || QUOTES.contains(&before))
                && next.is_some_and(|after| after.is_uppercase() || QUOTES.contains(&after)))
            || (character == ',' && is_letter(previous) && is_letter(next))
            || (matches!(character, '-' | '–' | '—' | '~' | ':' | '<' | '>' | '=' | '/')
                && is_letter_or_digit(previous)
                && is_letter(next));
        if is_infix {
            infixes.push((offset, byte_offset_of(index + 1)));
        }
        index += 1;
    }
    infixes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token_texts(enhancer: &ContextEnhancer, text: &str) -> Vec<String> {
        enhancer.tokens(text).iter().map(|token| text[token.start..token.end].to_string()).collect()
    }

    #[test]
    fn splits_tokens_as_spacy_does() {
        let enhancer = ContextEnhancer::new();
        assert_eq!(token_texts(&enhancer, "ssn:123-45-6789"), ["ssn:123", "-", "45", "-", "6789"]);
        assert_eq!(token_texts(&enhancer, "key=value"), ["key", "=", "value"]);
        assert_eq!(token_texts(&enhancer, "a.b@example.com"), ["a.b@example.com"]);
        assert_eq!(token_texts(&enhancer, "Foo.Bar"), ["Foo", ".", "Bar"]);
        assert_eq!(token_texts(&enhancer, "(202) 555-0147"), ["(", "202", ")", "555", "-", "0147"]);
        assert_eq!(token_texts(&enhancer, "user's don't"), ["user", "'s", "do", "n't"]);
        assert_eq!(token_texts(&enhancer, "10km 512MB 100ms end."), ["10", "km", "512", "MB", "100ms", "end", "."]);
        assert_eq!(token_texts(&enhancer, "abc-123 123-abc a/b"), ["abc-123", "123", "-", "abc", "a", "/", "b"]);
        assert_eq!(token_texts(&enhancer, "http://example.com/a?b=c."), ["http://example.com/a?b=c", "."]);
        assert_eq!(token_texts(&enhancer, "{\"ssn\":\"123-45-6789\"}"), ["{", "\"", "ssn\":\"123", "-", "45", "-", "6789", "\"", "}"]);
        assert_eq!(token_texts(&enhancer, "a  b\nc \n d"), ["a", " ", "b", "\n", "c", "\n ", "d"]);
        assert_eq!(token_texts(&enhancer, "2024-05-01T12:30:00Z"), ["2024", "-", "05", "-", "01T12:30:00Z"]);
    }

    #[test]
    fn boosts_hits_with_a_context_word_among_the_nearby_keywords() {
        let enhancer = ContextEnhancer::new();
        let hit = |start, end| Hit { start, end, entity: "X", score: 0.05, recognizer: "R" };
        let text = "patient ssn is 536-90-4399 today";
        let mut hits = vec![hit(15, 26)];
        enhancer.enhance(text, &mut hits, &[&["ssn".to_string()]]);
        assert_eq!(hits[0].score, 0.4);
        let text = "ssn one2 two2 three2 four2 five2 536-90-4399";
        let mut hits = vec![hit(34, 45)];
        enhancer.enhance(text, &mut hits, &[&["ssn".to_string()]]);
        assert_eq!(hits[0].score, 0.05);
        let text = "ssn:536-90-4399";
        let mut hits = vec![hit(4, 15)];
        enhancer.enhance(text, &mut hits, &[&["ssn".to_string()]]);
        assert_eq!(hits[0].score, 0.05);
    }
}

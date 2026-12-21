//! Presidio's `LemmaContextAwareEnhancer`: a hit's score rises by 0.35, to at least 0.4 and at
//! most 1.0, if one of its recognizer's context words is a substring of a keyword near it.
//!
//! Near means the keyword of the token where the hit starts and the five before it, and the
//! first keyword from that token on: Presidio's prefix window of 5 and suffix window of 0. A
//! token's lemma, in lower case, is a keyword if it is not a stop word, punctuation or `be`;
//! keywords are split at `:`, and a token counts as a keyword where its lemma is one of the
//! pieces, as in Presidio.
//!
//! Presidio takes tokens and lemmas from spaCy's `en_core_web_sm`. Here [`Context::tokens`]
//! follows the rules of spaCy's English tokenizer (whitespace, then prefixes, suffixes, URLs and
//! infixes), without its exceptions but for contractions. Lemmas are approximated without
//! spaCy's tagger (`Context::lemma`): forms of `be` become `be`, `-ing` and plural endings come off.
//! Only a context word that a lemma loses can tell the difference, and those are few.

use std::collections::HashSet;

use regex::Regex;

use crate::Hit;

/// How much a supporting context word adds, and the least score it leaves.
const FACTOR: f64 = 0.35;
const MIN_WITH_CONTEXT: f64 = 0.4;
/// Keywords taken from the hit's token backwards, that token included, and forwards.
const BACKWARD: usize = 6;
const FORWARD: usize = 1;

/// spaCy's English stop words.
const STOP_WORDS: &str = include_str!("stop_words.txt");

/// spaCy's `URL_MATCH`, with its classes of lower-case letters cut down to Latin-1.
const URL: &str = r"(?:(?:[\w\+\-\.]{2,})://)?(?:\S+(?::\S*)?@)?(?:(?!(?:10|127)(?:\.\d{1,3}){3})(?!(?:169\.254|192\.168)(?:\.\d{1,3}){2})(?!172\.(?:1[6-9]|2\d|3[0-1])(?:\.\d{1,3}){2})(?:[1-9]\d?|1\d\d|2[01]\d|22[0-3])(?:\.(?:1?\d{1,2}|2[0-4]\d|25[0-5])){2}(?:\.(?:[1-9]\d?|1\d\d|2[0-4]\d|25[0-4]))|(?:(?:[A-Za-z0-9\u00a1-\uffff][A-Za-z0-9\u00a1-\uffff_-]{0,62})?[A-Za-z0-9\u00a1-\uffff]\.)+(?:[a-z\u00df-\u00f6\u00f8-\u00ff]{2,63}))(?::\d{2,5})?(?:[/?#]\S*)?";

pub struct Context {
    url: Regex,
    stop: HashSet<&'static str>,
}

/// A token, by its byte span, and its lemma in lower case.
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub lemma: String,
}

impl Context {
    pub fn new() -> Context {
        let url = match Regex::new(URL) {
            Ok(r) => r,
            Err(e) => panic!("URL pattern refused: {:?}", e),
        };
        Context { url, stop: STOP_WORDS.lines().collect() }
    }

    /// Raises the score of each hit that its context words support. `words[i]` are the context
    /// words of the recognizer of `hits[i]`.
    pub fn enhance(&self, text: &str, hits: &mut [Hit], words: &[&'static [&'static str]]) {
        if hits.is_empty() {
            return;
        }
        let tokens = self.tokens(text);
        let keywords: HashSet<&str> = tokens
            .iter()
            .map(|t| t.lemma.as_str())
            .filter(|l| !self.stop.contains(l) && !l.chars().all(is_punct) && *l != "be")
            .flat_map(|l| l.split(':'))
            .collect();
        let is_keyword = |t: &Token| keywords.contains(t.lemma.as_str());
        for (hit, context) in hits.iter_mut().zip(words.iter()) {
            let Some(i) = tokens.iter().position(|t| t.start == hit.start || hit.start < t.end) else { continue };
            let backward = tokens[..=i].iter().rev().filter(|t| is_keyword(t)).take(BACKWARD);
            let forward = tokens[i..].iter().filter(|t| is_keyword(t)).take(FORWARD);
            let near: Vec<&str> = backward.chain(forward).map(|t| t.lemma.as_str()).collect();
            let supported = context.iter().any(|w| {
                let w = w.to_lowercase();
                near.iter().any(|k| k.contains(&w))
            });
            if supported {
                hit.score = (hit.score + FACTOR).max(MIN_WITH_CONTEXT).min(1.0);
            }
        }
    }

    /// The tokens of `text`, as spaCy's English tokenizer splits it.
    pub fn tokens(&self, text: &str) -> Vec<Token> {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        let mut in_space = text.chars().next().map(is_space).unwrap_or(false);
        for (i, c) in text.char_indices() {
            if is_space(c) != in_space {
                if start < i {
                    if in_space {
                        spans.push((start, i));
                    } else {
                        self.split_word(text, start, i, &mut spans);
                    }
                }
                // A single space after a word belongs to that word.
                start = if c == ' ' { i + 1 } else { i };
                in_space = !in_space;
            }
        }
        if start < text.len() {
            if in_space {
                spans.push((start, text.len()));
            } else {
                self.split_word(text, start, text.len(), &mut spans);
            }
        }
        spans.into_iter().map(|(s, e)| Token { start: s, end: e, lemma: self.lemma(&text[s..e]) }).collect()
    }

    /// Splits a run of non-space text: prefixes and suffixes come off, then what is left is one
    /// token if it is a URL, or is split at its infixes.
    fn split_word(&self, text: &str, mut start: usize, mut end: usize, spans: &mut Vec<(usize, usize)>) {
        let mut suffixes: Vec<(usize, usize)> = Vec::new();
        loop {
            let word = &text[start..end];
            if word.is_empty() {
                break;
            }
            let pre = prefix_len(word);
            let suf = suffix_len(&word[pre..]);
            if pre > 0 && suf > 0 && pre + suf <= word.len() {
                spans.push((start, start + pre));
                suffixes.push((end - suf, end));
                start += pre;
                end -= suf;
            } else if pre > 0 {
                spans.push((start, start + pre));
                start += pre;
            } else if suf > 0 {
                suffixes.push((end - suf, end));
                end -= suf;
            } else {
                break;
            }
        }
        if start < end {
            let word = &text[start..end];
            let infixes = infixes(word);
            // A URL's host has a dot, whether it is a name or an address.
            if infixes.is_empty() || (word.contains('.') && self.url.is_full_match(word)) {
                contraction(word, start, spans);
            } else {
                let mut at = 0;
                for (a, b) in infixes {
                    if a == 0 {
                        continue;
                    }
                    if a != at {
                        spans.push((start + at, start + a));
                    }
                    spans.push((start + a, start + b));
                    at = b;
                }
                if at < word.len() {
                    spans.push((start + at, end));
                }
            }
        }
        spans.extend(suffixes.into_iter().rev());
    }

    /// A token's lemma, in lower case, as spaCy would most likely give it. Stop words keep
    /// their form; forms of `be` become `be`; `-ing` comes off, and plural `-ies` becomes `-y`
    /// and plural `-s` comes off.
    fn lemma(&self, token: &str) -> String {
        let lower = token.to_lowercase();
        let n = lower.len();
        if self.stop.contains(lower.as_str()) || !lower.is_ascii() || n < 4 {
            return if matches!(lower.as_str(), "is" | "are" | "was" | "were" | "am" | "been" | "being") { "be".to_string() } else { lower };
        }
        let letters = lower.bytes().all(|b| b.is_ascii_alphabetic());
        if letters && lower.ends_with("ing") && n > 5 {
            return lower[..n - 3].to_string();
        }
        if letters && lower.ends_with("ies") && n > 4 {
            return format!("{}y", &lower[..n - 3]);
        }
        if lower.ends_with('s') && !lower.ends_with("ss") && !lower.ends_with("us") && !lower.ends_with("is") {
            return lower[..n - 1].to_string();
        }
        lower
    }
}

/// Splits `n't`, `'re`, `'ve`, `'ll`, `'d` and `'m` off a word, as spaCy's exceptions do.
fn contraction(word: &str, start: usize, spans: &mut Vec<(usize, usize)>) {
    let lower = word.to_ascii_lowercase();
    for ending in ["n't", "n’t", "'re", "'ve", "'ll", "'d", "'m", "’re", "’ve", "’ll", "’d", "’m"] {
        if lower.len() > ending.len() && lower.ends_with(ending) && lower[..lower.len() - ending.len()].chars().all(char::is_alphabetic) {
            let cut = start + word.len() - ending.len();
            spans.push((start, cut));
            spans.push((cut, start + word.len()));
            return;
        }
    }
    spans.push((start, start + word.len()));
}

/// Python's `str.isspace`.
fn is_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\u{1c}'..='\u{20}' | '\u{85}' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// Whether a character is in a Unicode punctuation category, as spaCy's `is_punct` asks.
fn is_punct(c: char) -> bool {
    matches!(
        c,
        '!'..='#' | '%'..='*' | ','..='/' | ':' | ';' | '?' | '@' | '['..=']' | '_' | '{' | '}'
            | '¡' | '§' | '«' | '¶' | '·' | '»' | '¿' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{2043}'
            | '\u{2045}'..='\u{2051}' | '\u{2053}'..='\u{205e}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}'
    )
}

/// spaCy's quotes, the class `CONCAT_QUOTES`, for what may stand around an infix `.`.
const QUOTES: &[char] = &['\'', '"', '”', '“', '`', '‘', '´', '’', '‚', ',', '„', '»', '«'];

/// Characters that are prefixes or suffixes alone: spaCy's punctuation and quotes.
const AFFIXES: &[char] = &[
    '…', ',', ':', ';', '!', '?', '¿', '¡', '(', ')', '[', ']', '{', '}', '<', '>', '_', '#', '*', '&', '\'', '"', '”',
    '“', '`', '‘', '´', '’', '‚', '„', '»', '«', '。', '？', '！', '，', '、', '；', '：', '～', '·',
];

const CURRENCIES: &[&str] = &["US$", "C$", "A$", "$", "£", "€", "¥", "฿", "₽", "₹", "₩", "₪", "₫", "₱", "₺", "₿"];

/// spaCy's units, which split off a number they follow.
const UNITS: &[&str] = &[
    "km", "km²", "km³", "m", "m²", "m³", "dm", "dm²", "dm³", "cm", "cm²", "cm³", "mm", "mm²", "mm³", "ha", "µm", "nm", "yd",
    "in", "ft", "kg", "g", "mg", "µg", "t", "lb", "oz", "m/s", "km/h", "kmh", "mph", "hPa", "Pa", "mbar", "mb", "MB", "kb",
    "KB", "gb", "GB", "tb", "TB", "T", "G", "M", "K", "%",
];

/// Symbols of category So that spaCy splits everywhere; the common ones.
fn is_icon(c: char) -> bool {
    matches!(c, '¦' | '©' | '®' | '°' | '\u{2100}'..='\u{214f}' | '\u{2190}'..='\u{21ff}' | '\u{2300}'..='\u{23ff}' | '\u{2500}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
}

/// The length of the prefix at the start of `word`, or 0.
fn prefix_len(word: &str) -> usize {
    let Some(c) = word.chars().next() else { return 0 };
    if word.starts_with("..") {
        return word.len() - word.trim_start_matches('.').len();
    }
    if c == '+' {
        let digit = word[1..].chars().next().map(|d| d.is_ascii_digit()).unwrap_or(false);
        return if digit { 0 } else { 1 };
    }
    if matches!(c, '§' | '%' | '=' | '—' | '–') || AFFIXES.contains(&c) || is_icon(c) {
        return c.len_utf8();
    }
    for currency in CURRENCIES {
        if word.starts_with(currency) {
            return currency.len();
        }
    }
    0
}

/// The length of the suffix at the end of `word`, or 0: the leftmost that a suffix rule allows.
fn suffix_len(word: &str) -> usize {
    if word.ends_with("..") {
        return word.len() - word.trim_end_matches('.').len();
    }
    // Rules match at most a few characters, so only the last few starts are tried, leftmost first.
    let mut first = word.len().saturating_sub(8);
    while !word.is_char_boundary(first) {
        first += 1;
    }
    for (i, _) in word[first..].char_indices() {
        if suffix_at(word, first + i) {
            return word.len() - first - i;
        }
    }
    0
}

/// Whether a suffix rule matches `word[i..]`, with `word[..i]` before it.
fn suffix_at(word: &str, i: usize) -> bool {
    let tail = &word[i..];
    let before = word[..i].chars().next_back();
    let mut tail_chars = tail.chars();
    let first = tail_chars.next();
    let single = first.is_some() && tail_chars.next().is_none();
    if single {
        let c = first.unwrap_or(' ');
        if AFFIXES.contains(&c) || c == '—' || c == '–' || is_icon(c) {
            return true;
        }
    }
    if matches!(tail, "'s" | "'S" | "’s" | "’S") {
        return true;
    }
    let after_digit = before.map(|b| b.is_ascii_digit()).unwrap_or(false);
    if after_digit && (tail == "+" || CURRENCIES.contains(&tail) || UNITS.contains(&tail)) {
        return true;
    }
    if tail == "." {
        let Some(b) = before else { return false };
        if b.is_ascii_digit() || b.is_lowercase() || matches!(b, '%' | '²' | '-' | '+' | '(' | '?' | ':' | ')') || is_punct(b) || QUOTES.contains(&b) {
            return true;
        }
        // Two capitals before it.
        let mut back = word[..i].chars().rev();
        let (x, y) = (back.next(), back.next());
        if x.map(char::is_uppercase).unwrap_or(false) && y.map(char::is_uppercase).unwrap_or(false) {
            return true;
        }
        if let (Some('C' | 'c' | 'F' | 'f' | 'K' | 'k'), Some('°')) = (x, y) {
            return true;
        }
    }
    false
}

/// The infixes of `word`, as byte spans, leftmost first and not overlapping.
fn infixes(word: &str) -> Vec<(usize, usize)> {
    // Every infix holds one of these, or a character past ASCII.
    if word.bytes().all(|b| b.is_ascii() && !b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~".contains(&b)) {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = word.char_indices().collect();
    let mut out = Vec::new();
    let mut k = 0;
    while k < chars.len() {
        let (at, c) = chars[k];
        let prev = if k > 0 { Some(chars[k - 1].1) } else { None };
        let next = chars.get(k + 1).map(|&(_, n)| n);
        let end_of = |j: usize| chars.get(j).map(|&(i, _)| i).unwrap_or(word.len());
        let letter = |x: Option<char>| x.map(char::is_alphabetic).unwrap_or(false);
        let alnum = |x: Option<char>| x.map(|x| x.is_alphabetic() || x.is_ascii_digit()).unwrap_or(false);
        let digit = |x: Option<char>| x.map(|x| x.is_ascii_digit()).unwrap_or(false);
        // `..` and longer runs of dots.
        if c == '.' && next == Some('.') {
            let mut j = k;
            while j < chars.len() && chars[j].1 == '.' {
                j += 1;
            }
            out.push((at, end_of(j)));
            k = j;
            continue;
        }
        let one = c == '…'
            || is_icon(c)
            || (digit(prev) && matches!(c, '+' | '-' | '*' | '^') && (digit(next) || next == Some('-')))
            || (c == '.'
                && prev.map(|p| p.is_lowercase() || QUOTES.contains(&p)).unwrap_or(false)
                && next.map(|n| n.is_uppercase() || QUOTES.contains(&n)).unwrap_or(false))
            || (c == ',' && letter(prev) && letter(next))
            || (matches!(c, '-' | '–' | '—' | '~' | ':' | '<' | '>' | '=' | '/') && alnum(prev) && letter(next));
        if one {
            out.push((at, end_of(k + 1)));
        }
        k += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(context: &Context, text: &str) -> Vec<String> {
        context.tokens(text).iter().map(|t| text[t.start..t.end].to_string()).collect()
    }

    #[test]
    fn splits_as_spacy_does() {
        let c = Context::new();
        assert_eq!(texts(&c, "ssn:123-45-6789"), ["ssn:123", "-", "45", "-", "6789"]);
        assert_eq!(texts(&c, "key=value"), ["key", "=", "value"]);
        assert_eq!(texts(&c, "a.b@example.com"), ["a.b@example.com"]);
        assert_eq!(texts(&c, "Foo.Bar"), ["Foo", ".", "Bar"]);
        assert_eq!(texts(&c, "(202) 555-0147"), ["(", "202", ")", "555", "-", "0147"]);
        assert_eq!(texts(&c, "user's don't"), ["user", "'s", "do", "n't"]);
        assert_eq!(texts(&c, "10km 512MB 100ms end."), ["10", "km", "512", "MB", "100ms", "end", "."]);
        assert_eq!(texts(&c, "abc-123 123-abc a/b"), ["abc-123", "123", "-", "abc", "a", "/", "b"]);
        assert_eq!(texts(&c, "http://example.com/a?b=c."), ["http://example.com/a?b=c", "."]);
        assert_eq!(texts(&c, "{\"ssn\":\"123-45-6789\"}"), ["{", "\"", "ssn\":\"123", "-", "45", "-", "6789", "\"", "}"]);
        assert_eq!(texts(&c, "a  b\nc \n d"), ["a", " ", "b", "\n", "c", "\n ", "d"]);
        assert_eq!(texts(&c, "2024-05-01T12:30:00Z"), ["2024", "-", "05", "-", "01T12:30:00Z"]);
    }

    #[test]
    fn boosts_with_context() {
        let c = Context::new();
        let hit = |start, end| Hit { start, end, entity: "X", score: 0.05, recognizer: "R" };
        let text = "patient ssn is 536-90-4399 today";
        let mut hits = vec![hit(15, 26)];
        c.enhance(text, &mut hits, &[&["ssn"]]);
        assert_eq!(hits[0].score, 0.4);
        // Six keywords back is too far.
        let text = "ssn one2 two2 three2 four2 five2 536-90-4399";
        let mut hits = vec![hit(34, 45)];
        c.enhance(text, &mut hits, &[&["ssn"]]);
        assert_eq!(hits[0].score, 0.05);
        // A token split by a colon is no keyword.
        let text = "ssn:536-90-4399";
        let mut hits = vec![hit(4, 15)];
        c.enhance(text, &mut hits, &[&["ssn"]]);
        assert_eq!(hits[0].score, 0.05);
    }
}

//! The token boundaries of spaCy's English tokenizer (spaCy 3.8, `en_core_web_sm`), and
//! Presidio's use of them: it widens each entity to whole spaCy tokens (`alignment_mode`
//! "expand") and drops one that would overlap the entity before.
//!
//! Text splits at whitespace. From each piece, prefixes and suffixes (punctuation, quotes,
//! currency, units after a number, a final period after a lowercase letter, ...) come off in
//! turn, unless what is left is a special case such as "Dr." or "don't". What remains is one
//! token if it looks like a URL, or else splits at infixes such as a hyphen between letters.
//! Last, a run of tokens that spells a special case, such as "Dr" "." from "x=Dr.", becomes
//! that special case's tokens.

use crate::tables::ICONS;
use crate::tokenizer::in_ranges;
use crate::Entity;
use std::collections::HashMap;

/// spaCy's special cases, one per line: the pieces a string splits into, between tabs.
const EXCEPTIONS: &str = include_str!("spacy_exceptions.txt");

const PREFIXES: &str = "§%=—–…,:;!?¿؟¡()[]{}<>_#*&。？！，、；：～·।،۔؛٪'\"”“`‘´’‚„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧";
const SUFFIXES: &str = "…,:;!?¿؟¡()[]{}<>_#*&。？！，、；：～·।،۔؛٪'\"”“`‘´’‚„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧—–";
const QUOTES: &str = "'\"”“`‘´’‚,„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧";
/// What a final period may follow, besides digits and lowercase letters.
const BEFORE_PERIOD: &str = "%²-+…,:;!?¿؟¡()[]{}<>_#*&。？！，、；：～·।،۔؛٪|'\"”“`‘´’‚„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧";
const CURRENCIES: &[&str] = &["$", "£", "€", "¥", "฿", "US$", "C$", "A$", "₽", "﷼", "₴", "₠", "₡", "₢", "₣", "₤",
    "₥", "₦", "₧", "₨", "₩", "₪", "₫", "₭", "₮", "₯", "₰", "₱", "₲", "₳", "₵", "₶", "₷", "₸", "₹", "₺", "₻", "₼", "₾", "₿"];
const UNITS: &[&str] = &["km", "km²", "km³", "m", "m²", "m³", "dm", "dm²", "dm³", "cm", "cm²", "cm³", "mm", "mm²",
    "mm³", "ha", "µm", "nm", "yd", "in", "ft", "kg", "g", "mg", "µg", "t", "lb", "oz", "m/s", "km/h", "kmh", "mph",
    "hPa", "Pa", "mbar", "mb", "MB", "kb", "KB", "gb", "GB", "tb", "TB", "T", "G", "M", "K", "%", "км", "км²", "км³",
    "м", "м²", "м³", "дм", "дм²", "дм³", "см", "см²", "см³", "мм", "мм²", "мм³", "нм", "кг", "г", "мг", "м/с", "км/ч",
    "кПа", "Па", "мбар", "Кб", "КБ", "кб", "Мб", "МБ", "мб", "Гб", "ГБ", "гб", "Тб", "ТБ"];
const HYPHENS: &[&str] = &["-", "–", "—", "--", "---", "——", "~"];

/// spaCy's English tokenizer, as far as its token boundaries go.
pub struct Tokenizer {
    /// Each special case, and the byte lengths of its pieces.
    special: HashMap<String, Vec<usize>>,
    /// The special cases with an affix, as the tokens they split into without special cases,
    /// by their first token.
    spelled: HashMap<String, Vec<Vec<String>>>,
}

impl Tokenizer {
    pub fn new() -> Tokenizer {
        let mut special = HashMap::new();
        for line in EXCEPTIONS.lines() {
            special.insert(line.replace('\t', ""), line.split('\t').map(|piece| piece.len()).collect());
        }
        let mut tokenizer = Tokenizer { special, spelled: HashMap::new() };
        let mut spelled: HashMap<String, Vec<Vec<String>>> = HashMap::new();
        for key in tokenizer.special.keys() {
            if prefix(key).is_some() || suffix(key).is_some() || !infix_matches(key).is_empty() {
                let mut pieces = Vec::new();
                tokenizer.split(key, 0, key.len(), false, &mut pieces);
                let pieces: Vec<String> = pieces.iter().map(|&(s, e)| key[s..e].to_string()).collect();
                spelled.entry(pieces[0].clone()).or_default().push(pieces);
            }
        }
        tokenizer.spelled = spelled;
        tokenizer
    }

    /// The byte ranges of the tokens of `text`, in order; whitespace is in none.
    pub fn tokens(&self, text: &str) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
            match (start, is_space(c)) {
                (None, false) => start = Some(i),
                (Some(s), true) => {
                    self.split(text, s, i, true, &mut out);
                    start = None;
                }
                _ => {}
            }
        }
        self.respell(text, out)
    }

    /// spaCy's last step: runs of tokens that spell special cases, longest first and then
    /// earliest, each unless its first or last token is in one taken before; those whose text
    /// is a special case become its tokens.
    fn respell(&self, text: &str, tokens: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
        let word = |i: usize| &text[tokens[i].0..tokens[i].1];
        // Whitespace other than one space between tokens is a token of its own to spaCy.
        let joined = |i: usize| matches!(&text[tokens[i - 1].1..tokens[i].0], "" | " ");
        let mut runs = Vec::new();
        for first in 0..tokens.len() {
            for pieces in self.spelled.get(word(first)).into_iter().flatten() {
                let end = first + pieces.len();
                if end <= tokens.len() && (1..pieces.len()).all(|j| joined(first + j) && word(first + j) == pieces[j]) {
                    runs.push(first..end);
                }
            }
        }
        if runs.is_empty() {
            return tokens;
        }
        runs.sort_by_key(|run| (std::cmp::Reverse(run.len()), run.start));
        let mut seen = vec![false; tokens.len()];
        let mut taken = Vec::new();
        for run in runs {
            if !seen[run.start] && !seen[run.end - 1] {
                taken.push(run.clone());
            }
            run.for_each(|i| seen[i] = true);
        }
        taken.sort_by_key(|run| run.start);
        let mut out = Vec::with_capacity(tokens.len());
        let mut next = 0;
        for run in taken {
            out.extend_from_slice(&tokens[next..run.start]);
            let (start, end) = (tokens[run.start].0, tokens[run.end - 1].1);
            if !self.special(&text[start..end], start, true, &mut out) {
                out.extend_from_slice(&tokens[run.clone()]);
            }
            next = run.end;
        }
        out.extend_from_slice(&tokens[next..]);
        out
    }

    /// The tokens of the piece `text[start..end]`, which has no whitespace, with or without
    /// `specials` cases.
    fn split(&self, text: &str, mut start: usize, mut end: usize, specials: bool, out: &mut Vec<(usize, usize)>) {
        let mut suffixes = Vec::new();
        'pieces: while start < end {
            if self.special(&text[start..end], start, specials, out) {
                start = end;
                break;
            }
            loop {
                let piece = &text[start..end];
                let front = prefix(piece);
                if front.is_none() && suffix(piece).is_none() {
                    break;
                }
                if self.special(piece, start, specials, out) {
                    start = end;
                    break 'pieces;
                }
                if let Some(length) = front {
                    out.push((start, start + length));
                    start += length;
                    if specials && self.special.contains_key(&text[start..end]) {
                        continue 'pieces;
                    }
                }
                if let Some(at) = suffix(&text[start..end]) {
                    suffixes.push((start + at, end));
                    end = start + at;
                }
                if start == end {
                    break;
                }
            }
            if start < end {
                let piece = &text[start..end];
                if self.special(piece, start, specials, out) {
                } else if is_url(piece) {
                    out.push((start, end));
                } else {
                    infixes(piece, start, out);
                }
            }
            start = end;
        }
        out.extend(suffixes.into_iter().rev());
    }

    /// The pieces of `piece`, at `start`, if it is a special case and `specials` are on.
    fn special(&self, piece: &str, mut start: usize, specials: bool, out: &mut Vec<(usize, usize)>) -> bool {
        let Some(lengths) = self.special.get(piece).filter(|_| specials) else {
            return false;
        };
        for &length in lengths {
            out.push((start, start + length));
            start += length;
        }
        true
    }

    /// Presidio's step after the model: each entity widened to the tokens it touches, unless
    /// it starts before the end of the one kept before it.
    pub fn expand(&self, text: &str, entities: Vec<Entity>) -> Vec<Entity> {
        let tokens = self.tokens(text);
        let mut kept = Vec::new();
        let mut previous_end = 0;
        for entity in entities {
            if entity.start < previous_end || entity.end <= entity.start {
                continue;
            }
            let start = tokens.iter().find(|t| t.0 <= entity.start && entity.start < t.1).map_or(entity.start, |t| t.0);
            let end = tokens.iter().find(|t| t.0 < entity.end && entity.end <= t.1).map_or(entity.end, |t| t.1);
            if start < previous_end {
                continue;
            }
            previous_end = entity.end;
            kept.push(Entity { start, end, ..entity });
        }
        kept
    }
}

/// Python's `str.isspace`.
fn is_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\u{1C}'..='\u{1F}' | ' ' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn is_icon(c: char) -> bool {
    in_ranges(ICONS, c)
}

/// A letter with no case counts as both lower and upper, as in spaCy's classes.
fn is_lower(c: char) -> bool {
    c.is_lowercase() || (c.is_alphabetic() && !c.is_uppercase())
}

fn is_upper(c: char) -> bool {
    c.is_uppercase() || (c.is_alphabetic() && !c.is_lowercase())
}

/// The length of the prefix at the start of `piece`, if it has one.
fn prefix(piece: &str) -> Option<usize> {
    let mut chars = piece.chars();
    let first = chars.next()?;
    let second = chars.next();
    for currency in ["US$", "C$", "A$"] {
        if piece.starts_with(currency) {
            return Some(currency.len());
        }
    }
    if first == '+' {
        return if second.is_some_and(|c| c.is_ascii_digit()) { None } else { Some(1) };
    }
    if first == '.' {
        let dots = piece.bytes().take_while(|&b| b == b'.').count();
        return if dots >= 2 { Some(dots) } else { None };
    }
    let mut buffer = [0u8; 4];
    let single = PREFIXES.contains(first) || is_icon(first) || CURRENCIES.contains(&&*first.encode_utf8(&mut buffer));
    if single { Some(first.len_utf8()) } else { None }
}

/// Where the suffix at the end of `piece` starts, if it has one: the earliest start from which
/// a rule matches the rest.
fn suffix(piece: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = piece.char_indices().collect();
    for (k, &(at, c)) in chars.iter().enumerate() {
        let rest = &piece[at..];
        let before = |back: usize| if k >= back { Some(chars[k - back].1) } else { None };
        let after_digit = before(1).is_some_and(|b| b.is_ascii_digit());
        let one = rest.chars().count() == 1;
        let matched = (one && (SUFFIXES.contains(c) || is_icon(c)))
            || rest == "……"
            || (rest.len() >= 2 && rest.bytes().all(|b| b == b'.'))
            || matches!(rest, "'s" | "'S" | "’s" | "’S")
            || (rest == "+" && after_digit)
            || (rest == "." && before(2) == Some('°') && before(1).is_some_and(|b| "FfCcKk".contains(b)))
            || (after_digit && (CURRENCIES.contains(&rest) || UNITS.contains(&rest)))
            || (rest == "." && before(1).is_some_and(|b| b.is_ascii_digit() || is_lower(b) || BEFORE_PERIOD.contains(b)))
            || (rest == "." && before(1).is_some_and(is_upper) && before(2).is_some_and(is_upper));
        if matched {
            return Some(at);
        }
    }
    None
}

/// Whether `piece` matches spaCy's URL pattern: an optional scheme and user, a host that is a
/// dotted name ending in two or more lowercase letters or an IPv4 address, an optional port, and
/// an optional path.
fn is_url(piece: &str) -> bool {
    let mut rest = piece;
    if let Some(at) = piece.find("://") {
        let scheme = &piece[..at];
        if scheme.chars().count() >= 2 && scheme.chars().all(|c| c.is_alphanumeric() || "_+-.".contains(c)) {
            rest = &piece[at + 3..];
        }
    }
    // The user part ends at some '@'; try each, and none.
    let mut starts = vec![0];
    starts.extend(rest.match_indices('@').map(|(i, _)| i + 1).filter(|&i| i > 1));
    starts.iter().any(|&from| host_and_path(&rest[from..]))
}

fn host_and_path(text: &str) -> bool {
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    let mut host = &text[..end];
    if let Some(colon) = host.rfind(':') {
        let port = &host[colon + 1..];
        if (2..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit()) {
            host = &host[..colon];
        }
    }
    is_ipv4(host) || is_domain(host)
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().is_ok_and(|n| n <= 255))
}

fn is_domain(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let Some((top, names)) = labels.split_last() else {
        return false;
    };
    let name_char = |c: char| c.is_ascii_alphanumeric() || ('\u{A1}'..='\u{FFFF}').contains(&c);
    let good_name = |name: &&str| {
        let count = name.chars().count();
        (1..=64).contains(&count)
            && name.chars().all(|c| name_char(c) || c == '_' || c == '-')
            && name.chars().next().is_some_and(name_char)
            && name.chars().last().is_some_and(name_char)
    };
    let length = top.chars().count();
    !names.is_empty() && names.iter().all(good_name) && (2..=63).contains(&length) && top.chars().all(is_lower)
}

/// Splits `piece`, at `offset`, at its infixes, which are tokens of their own; one at the
/// very start does not split.
fn infixes(piece: &str, offset: usize, out: &mut Vec<(usize, usize)>) {
    let mut last = 0;
    for (at, end) in infix_matches(piece) {
        if at == 0 {
            continue;
        }
        if last < at {
            out.push((offset + last, offset + at));
        }
        out.push((offset + at, offset + end));
        last = end;
    }
    if last < piece.len() {
        out.push((offset + last, offset + piece.len()));
    }
}

/// The byte ranges of the infixes in `piece`, left to right, none overlapping.
fn infix_matches(piece: &str) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = piece.char_indices().collect();
    let char_at = |k: usize| chars.get(k).map(|&(_, c)| c);
    let mut found = Vec::new();
    let mut k = 0;
    while k < chars.len() {
        let (at, c) = chars[k];
        let before = if k > 0 { Some(chars[k - 1].1) } else { None };
        let alnum_before = before.is_some_and(|b| b.is_alphabetic() || b.is_ascii_digit());
        let mut length = 0;
        if c == '.' && char_at(k + 1) == Some('.') {
            length = chars[k..].iter().take_while(|&&(_, d)| d == '.').count();
        } else if c == '…' || is_icon(c) {
            length = 1;
        } else if "+-*^".contains(c) && before.is_some_and(|b| b.is_ascii_digit()) && char_at(k + 1).is_some_and(|n| n.is_ascii_digit() || n == '-') {
            length = 1;
        } else if c == '.' && before.is_some_and(|b| is_lower(b) || QUOTES.contains(b)) && char_at(k + 1).is_some_and(|n| is_upper(n) || QUOTES.contains(n)) {
            length = 1;
        } else if c == ',' && before.is_some_and(char::is_alphabetic) && char_at(k + 1).is_some_and(char::is_alphabetic) {
            length = 1;
        } else if alnum_before {
            for hyphen in HYPHENS {
                let n = hyphen.chars().count();
                let matches = chars[k..].iter().take(n).map(|&(_, d)| d).eq(hyphen.chars());
                if matches && char_at(k + n).is_some_and(char::is_alphabetic) {
                    length = n;
                    break;
                }
            }
            if length == 0 && ":<>=/".contains(c) && char_at(k + 1).is_some_and(char::is_alphabetic) {
                length = 1;
            }
        }
        if length == 0 {
            k += 1;
            continue;
        }
        found.push((at, chars.get(k + length).map_or(piece.len(), |&(i, _)| i)));
        k += length;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<&str> {
        Tokenizer::new().tokens(text).iter().map(|&(s, e)| &text[s..e]).collect()
    }

    #[test]
    fn splits_like_spacy() {
        // Each expectation is spaCy's own output.
        assert_eq!(words("(MRN 48213977), phone (202) 555-0147"), ["(", "MRN", "48213977", ")", ",", "phone", "(", "202", ")", "555", "-", "0147"]);
        assert_eq!(words("Jean-Luc at St. Mary's on 2024-03-01"), ["Jean", "-", "Luc", "at", "St.", "Mary", "'s", "on", "2024", "-", "03", "-", "01"]);
        assert_eq!(words("user=jdoe id=48213977 mrn:48213977 MRN-48213977 dob=03/04/1975"), ["user", "=", "jdoe", "id=48213977", "mrn:48213977", "MRN-48213977", "dob=03/04/1975"]);
        assert_eq!(words("a.b@c.com http://x.org/a?b=1 e-mail 3/4/2024 12:30pm $5.00 50% U.S. Dr. Smith's"),
            ["a.b@c.com", "http://x.org/a?b=1", "e", "-", "mail", "3/4/2024", "12:30pm", "$", "5.00", "50", "%", "U.S.", "Dr.", "Smith", "'s"]);
        assert_eq!(words("attending=Dr.Lee provider=Dr. Ms.O'Brien Dr ."), ["attending", "=", "Dr.", "Lee", "provider", "=", "Dr.", "Ms.", "O'Brien", "Dr", "."]);
        assert_eq!(words("msg=\"patient John O'Brien, DOB\"... done!"), ["msg=\"patient", "John", "O'Brien", ",", "DOB", "\"", "...", "done", "!"]);
        assert_eq!(words("café's naïve ... -- foo--bar 5x10 10km 5'11\" don't"), ["café", "'s", "naïve", "...", "--", "foo", "--", "bar", "5x10", "10", "km", "5'11", "\"", "do", "n't"]);
        assert_eq!(words("  "), Vec::<&str>::new());
    }

    #[test]
    fn expands_to_tokens() {
        let tokenizer = Tokenizer::new();
        let text = "id=48213977 for Mary";
        let e = |start, end| Entity { start, end, label: "ID".to_string(), score: 0.5 };
        let found = tokenizer.expand(text, vec![e(3, 8), e(8, 11), e(17, 19)]);
        // The second starts before the first's end as the model gave it, so it is dropped.
        assert_eq!(found.iter().map(|e| (e.start, e.end)).collect::<Vec<_>>(), vec![(0, 11), (16, 20)]);
    }
}

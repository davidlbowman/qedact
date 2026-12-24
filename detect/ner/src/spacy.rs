use crate::tables::{in_ranges, ICONS};
use crate::Entity;
use std::collections::HashMap;

const SPECIAL_CASES: &str = include_str!("spacy_exceptions.txt");

const PREFIXES: &str = "§%=—–…,:;!?¿؟¡()[]{}<>_#*&。？！，、；：～·।،۔؛٪'\"”“`‘´’‚„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧";
const SUFFIXES: &str = "…,:;!?¿؟¡()[]{}<>_#*&。？！，、；：～·।،۔؛٪'\"”“`‘´’‚„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧—–";
const QUOTES: &str = "'\"”“`‘´’‚,„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧";
const ALSO_BEFORE_A_FINAL_PERIOD: &str = "%²-+…,:;!?¿؟¡()[]{}<>_#*&。？！，、；：～·।،۔؛٪|'\"”“`‘´’‚„»«「」『』（）〔〕【】《》〈〉〈〉⟦⟧";
const CURRENCIES: &[&str] = &["$", "£", "€", "¥", "฿", "US$", "C$", "A$", "₽", "﷼", "₴", "₠", "₡", "₢", "₣", "₤",
    "₥", "₦", "₧", "₨", "₩", "₪", "₫", "₭", "₮", "₯", "₰", "₱", "₲", "₳", "₵", "₶", "₷", "₸", "₹", "₺", "₻", "₼", "₾", "₿"];
const UNITS: &[&str] = &["km", "km²", "km³", "m", "m²", "m³", "dm", "dm²", "dm³", "cm", "cm²", "cm³", "mm", "mm²",
    "mm³", "ha", "µm", "nm", "yd", "in", "ft", "kg", "g", "mg", "µg", "t", "lb", "oz", "m/s", "km/h", "kmh", "mph",
    "hPa", "Pa", "mbar", "mb", "MB", "kb", "KB", "gb", "GB", "tb", "TB", "T", "G", "M", "K", "%", "км", "км²", "км³",
    "м", "м²", "м³", "дм", "дм²", "дм³", "см", "см²", "см³", "мм", "мм²", "мм³", "нм", "кг", "г", "мг", "м/с", "км/ч",
    "кПа", "Па", "мбар", "Кб", "КБ", "кб", "Мб", "МБ", "мб", "Гб", "ГБ", "гб", "Тб", "ТБ"];
const MULTI_CHARACTER_CURRENCY_PREFIXES: [&str; 3] = ["US$", "C$", "A$"];
const HYPHENS: &[&str] = &["-", "–", "—", "--", "---", "——", "~"];

pub struct Tokenizer {
    special_cases: HashMap<String, Vec<usize>>,
    special_cases_with_affixes_by_first_token: HashMap<String, Vec<Vec<String>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum SpecialCases {
    Applied,
    Ignored,
}

impl Tokenizer {
    pub fn new() -> Tokenizer {
        let mut special_cases = HashMap::new();
        for line in SPECIAL_CASES.lines() {
            special_cases.insert(line.replace('\t', ""), line.split('\t').map(|piece| piece.len()).collect());
        }
        let mut tokenizer = Tokenizer { special_cases, special_cases_with_affixes_by_first_token: HashMap::new() };
        let mut with_affixes: HashMap<String, Vec<Vec<String>>> = HashMap::new();
        for special_case in tokenizer.special_cases.keys() {
            if prefix_length(special_case).is_some() || suffix_start(special_case).is_some() || !infix_spans(special_case).is_empty() {
                let mut spans = Vec::new();
                tokenizer.split_piece(special_case, 0, special_case.len(), SpecialCases::Ignored, &mut spans);
                let tokens: Vec<String> = spans.iter().map(|&(start, end)| special_case[start..end].to_string()).collect();
                with_affixes.entry(tokens[0].clone()).or_default().push(tokens);
            }
        }
        tokenizer.special_cases_with_affixes_by_first_token = with_affixes;
        tokenizer
    }

    pub fn tokens(&self, text: &str) -> Vec<(usize, usize)> {
        let mut tokens = Vec::new();
        let mut piece_start = None;
        for (offset, character) in text.char_indices().chain([(text.len(), ' ')]) {
            match (piece_start, is_python_space(character)) {
                (None, false) => piece_start = Some(offset),
                (Some(start), true) => {
                    self.split_piece(text, start, offset, SpecialCases::Applied, &mut tokens);
                    piece_start = None;
                }
                _ => {}
            }
        }
        self.retokenize_runs_that_spell_special_cases(text, tokens)
    }

    fn retokenize_runs_that_spell_special_cases(&self, text: &str, tokens: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
        let word = |token: usize| &text[tokens[token].0..tokens[token].1];
        let at_most_one_space_before = |token: usize| matches!(&text[tokens[token - 1].1..tokens[token].0], "" | " ");
        let mut runs = Vec::new();
        for first in 0..tokens.len() {
            for spelling in self.special_cases_with_affixes_by_first_token.get(word(first)).into_iter().flatten() {
                let end = first + spelling.len();
                if end <= tokens.len() && (1..spelling.len()).all(|offset| at_most_one_space_before(first + offset) && word(first + offset) == spelling[offset]) {
                    runs.push(first..end);
                }
            }
        }
        if runs.is_empty() {
            return tokens;
        }
        runs.sort_by_key(|run| (std::cmp::Reverse(run.len()), run.start));
        let mut in_earlier_run = vec![false; tokens.len()];
        let mut taken = Vec::new();
        for run in runs {
            if !in_earlier_run[run.start] && !in_earlier_run[run.end - 1] {
                taken.push(run.clone());
            }
            run.for_each(|token| in_earlier_run[token] = true);
        }
        taken.sort_by_key(|run| run.start);
        let mut retokenized = Vec::with_capacity(tokens.len());
        let mut next = 0;
        for run in taken {
            retokenized.extend_from_slice(&tokens[next..run.start]);
            let (start, end) = (tokens[run.start].0, tokens[run.end - 1].1);
            if !self.push_special_case(&text[start..end], start, SpecialCases::Applied, &mut retokenized) {
                retokenized.extend_from_slice(&tokens[run.clone()]);
            }
            next = run.end;
        }
        retokenized.extend_from_slice(&tokens[next..]);
        retokenized
    }

    fn split_piece(&self, text: &str, mut start: usize, mut end: usize, special_cases: SpecialCases, tokens: &mut Vec<(usize, usize)>) {
        let mut suffixes = Vec::new();
        'pieces: while start < end {
            if self.push_special_case(&text[start..end], start, special_cases, tokens) {
                start = end;
                break;
            }
            loop {
                let piece = &text[start..end];
                let prefix = prefix_length(piece);
                if prefix.is_none() && suffix_start(piece).is_none() {
                    break;
                }
                if self.push_special_case(piece, start, special_cases, tokens) {
                    start = end;
                    break 'pieces;
                }
                if let Some(length) = prefix {
                    tokens.push((start, start + length));
                    start += length;
                    if special_cases == SpecialCases::Applied && self.special_cases.contains_key(&text[start..end]) {
                        continue 'pieces;
                    }
                }
                if let Some(suffix) = suffix_start(&text[start..end]) {
                    suffixes.push((start + suffix, end));
                    end = start + suffix;
                }
                if start == end {
                    break;
                }
            }
            if start < end {
                let piece = &text[start..end];
                if !self.push_special_case(piece, start, special_cases, tokens) {
                    if is_url(piece) {
                        tokens.push((start, end));
                    } else {
                        split_at_infixes(piece, start, tokens);
                    }
                }
            }
            start = end;
        }
        tokens.extend(suffixes.into_iter().rev());
    }

    fn push_special_case(&self, piece: &str, mut start: usize, special_cases: SpecialCases, tokens: &mut Vec<(usize, usize)>) -> bool {
        let Some(lengths) = self.special_cases.get(piece).filter(|_| special_cases == SpecialCases::Applied) else {
            return false;
        };
        for &length in lengths {
            tokens.push((start, start + length));
            start += length;
        }
        true
    }

    pub fn expand_to_whole_tokens(&self, text: &str, entities: Vec<Entity>) -> Vec<Entity> {
        if entities.is_empty() {
            return entities;
        }
        let tokens = self.tokens(text);
        let are_in_order = tokens.iter().all(|token| token.0 < token.1) && tokens.windows(2).all(|pair| pair[0].1 <= pair[1].0);
        let token_holding_start = |start: usize| {
            if are_in_order {
                tokens.get(tokens.partition_point(|token| token.1 <= start)).filter(|token| token.0 <= start)
            } else {
                tokens.iter().find(|token| token.0 <= start && start < token.1)
            }
        };
        let token_holding_end = |end: usize| {
            if are_in_order {
                tokens.get(tokens.partition_point(|token| token.1 < end)).filter(|token| token.0 < end)
            } else {
                tokens.iter().find(|token| token.0 < end && end <= token.1)
            }
        };
        let mut kept = Vec::new();
        let mut previous_end = 0;
        for entity in entities {
            if entity.start < previous_end || entity.end <= entity.start {
                continue;
            }
            let start = token_holding_start(entity.start).map_or(entity.start, |token| token.0);
            let end = token_holding_end(entity.end).map_or(entity.end, |token| token.1);
            if start < previous_end {
                continue;
            }
            previous_end = entity.end;
            kept.push(Entity { start, end, ..entity });
        }
        kept
    }
}

fn is_python_space(character: char) -> bool {
    matches!(character, '\t'..='\r' | '\u{1C}'..='\u{1F}' | ' ' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn is_icon(character: char) -> bool {
    in_ranges(ICONS, character)
}

fn is_lower_or_caseless(character: char) -> bool {
    character.is_lowercase() || (character.is_alphabetic() && !character.is_uppercase())
}

fn is_upper_or_caseless(character: char) -> bool {
    character.is_uppercase() || (character.is_alphabetic() && !character.is_lowercase())
}

fn prefix_length(piece: &str) -> Option<usize> {
    let mut characters = piece.chars();
    let first = characters.next()?;
    let second = characters.next();
    for currency in MULTI_CHARACTER_CURRENCY_PREFIXES {
        if piece.starts_with(currency) {
            return Some(currency.len());
        }
    }
    if first == '+' {
        return if second.is_some_and(|character| character.is_ascii_digit()) { None } else { Some(1) };
    }
    if first == '.' {
        let dots = piece.bytes().take_while(|&byte| byte == b'.').count();
        return if dots >= 2 { Some(dots) } else { None };
    }
    let mut encoded = [0u8; 4];
    let is_prefix = PREFIXES.contains(first) || is_icon(first) || CURRENCIES.contains(&&*first.encode_utf8(&mut encoded));
    if is_prefix { Some(first.len_utf8()) } else { None }
}

fn suffix_start(piece: &str) -> Option<usize> {
    let characters: Vec<(usize, char)> = piece.char_indices().collect();
    for (index, &(at, character)) in characters.iter().enumerate() {
        let rest = &piece[at..];
        let back = |distance: usize| if index >= distance { Some(characters[index - distance].1) } else { None };
        let after_digit = back(1).is_some_and(|previous| previous.is_ascii_digit());
        let is_last_character = index + 1 == characters.len();
        let final_period = rest == ".";
        let matched = (is_last_character && (SUFFIXES.contains(character) || is_icon(character)))
            || rest == "……"
            || (rest.len() >= 2 && rest.bytes().all(|byte| byte == b'.'))
            || matches!(rest, "'s" | "'S" | "’s" | "’S")
            || (rest == "+" && after_digit)
            || (final_period && back(2) == Some('°') && back(1).is_some_and(|scale| "FfCcKk".contains(scale)))
            || (after_digit && (CURRENCIES.contains(&rest) || UNITS.contains(&rest)))
            || (final_period && back(1).is_some_and(|previous| previous.is_ascii_digit() || is_lower_or_caseless(previous) || ALSO_BEFORE_A_FINAL_PERIOD.contains(previous)))
            || (final_period && back(1).is_some_and(is_upper_or_caseless) && back(2).is_some_and(is_upper_or_caseless));
        if matched {
            return Some(at);
        }
    }
    None
}

fn is_url(piece: &str) -> bool {
    let mut rest = piece;
    if let Some(at) = piece.find("://") {
        let scheme = &piece[..at];
        if scheme.chars().count() >= 2 && scheme.chars().all(|character| character.is_alphanumeric() || "_+-.".contains(character)) {
            rest = &piece[at + 3..];
        }
    }
    let mut host_starts_after_each_user = vec![0];
    host_starts_after_each_user.extend(rest.match_indices('@').map(|(at, _)| at + 1).filter(|&host_start| host_start > 1));
    host_starts_after_each_user.iter().any(|&host_start| is_host_and_path(&rest[host_start..]))
}

fn is_host_and_path(text: &str) -> bool {
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    let mut host = &text[..end];
    if let Some(colon) = host.rfind(':') {
        let port = &host[colon + 1..];
        if (2..=5).contains(&port.len()) && port.bytes().all(|byte| byte.is_ascii_digit()) {
            host = &host[..colon];
        }
    }
    is_ipv4(host) || is_domain(host)
}

fn is_ipv4(host: &str) -> bool {
    let octets: Vec<&str> = host.split('.').collect();
    let is_octet = |octet: &&str| {
        (1..=3).contains(&octet.len()) && octet.bytes().all(|byte| byte.is_ascii_digit()) && octet.parse::<u32>().is_ok_and(|value| value <= 255)
    };
    octets.len() == 4 && octets.iter().all(is_octet)
}

fn is_domain(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let Some((top_level, names)) = labels.split_last() else {
        return false;
    };
    let is_name_character = |character: char| character.is_ascii_alphanumeric() || ('\u{A1}'..='\u{FFFF}').contains(&character);
    let is_good_name = |name: &&str| {
        let length = name.chars().count();
        (1..=64).contains(&length)
            && name.chars().all(|character| is_name_character(character) || character == '_' || character == '-')
            && name.chars().next().is_some_and(is_name_character)
            && name.chars().last().is_some_and(is_name_character)
    };
    let top_level_length = top_level.chars().count();
    !names.is_empty() && names.iter().all(is_good_name) && (2..=63).contains(&top_level_length) && top_level.chars().all(is_lower_or_caseless)
}

fn split_at_infixes(piece: &str, offset: usize, tokens: &mut Vec<(usize, usize)>) {
    let mut last = 0;
    for (at, end) in infix_spans(piece) {
        if at == 0 {
            continue;
        }
        if last < at {
            tokens.push((offset + last, offset + at));
        }
        tokens.push((offset + at, offset + end));
        last = end;
    }
    if last < piece.len() {
        tokens.push((offset + last, offset + piece.len()));
    }
}

fn infix_spans(piece: &str) -> Vec<(usize, usize)> {
    let characters: Vec<(usize, char)> = piece.char_indices().collect();
    let character_at = |index: usize| characters.get(index).map(|&(_, character)| character);
    let mut spans = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let (at, character) = characters[index];
        let previous = if index > 0 { Some(characters[index - 1].1) } else { None };
        let next = character_at(index + 1);
        let alphanumeric_before = previous.is_some_and(|previous| previous.is_alphabetic() || previous.is_ascii_digit());
        let mut length = 0;
        if character == '.' && next == Some('.') {
            length = characters[index..].iter().take_while(|&&(_, following)| following == '.').count();
        } else if character == '…' || is_icon(character) {
            length = 1;
        } else if "+-*^".contains(character)
            && previous.is_some_and(|previous| previous.is_ascii_digit())
            && next.is_some_and(|next| next.is_ascii_digit() || next == '-')
        {
            length = 1;
        } else if character == '.'
            && previous.is_some_and(|previous| is_lower_or_caseless(previous) || QUOTES.contains(previous))
            && next.is_some_and(|next| is_upper_or_caseless(next) || QUOTES.contains(next))
        {
            length = 1;
        } else if character == ',' && previous.is_some_and(char::is_alphabetic) && next.is_some_and(char::is_alphabetic) {
            length = 1;
        } else if alphanumeric_before {
            for hyphen in HYPHENS {
                let hyphen_length = hyphen.chars().count();
                let matches = characters[index..].iter().take(hyphen_length).map(|&(_, following)| following).eq(hyphen.chars());
                if matches && character_at(index + hyphen_length).is_some_and(char::is_alphabetic) {
                    length = hyphen_length;
                    break;
                }
            }
            if length == 0 && ":<>=/".contains(character) && next.is_some_and(char::is_alphabetic) {
                length = 1;
            }
        }
        if length == 0 {
            index += 1;
            continue;
        }
        spans.push((at, characters.get(index + length).map_or(piece.len(), |&(end, _)| end)));
        index += length;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<&str> {
        Tokenizer::new().tokens(text).iter().map(|&(start, end)| &text[start..end]).collect()
    }

    #[test]
    fn splits_as_spacy_3_8_does() {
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
    fn expands_entities_to_whole_tokens_and_drops_ones_overlapping_the_last_kept() {
        let tokenizer = Tokenizer::new();
        let text = "id=48213977 for Mary";
        let entity = |start, end| Entity { start, end, label: "ID".to_string(), score: 0.5 };
        let found = tokenizer.expand_to_whole_tokens(text, vec![entity(3, 8), entity(8, 11), entity(17, 19)]);
        assert_eq!(found.iter().map(|entity| (entity.start, entity.end)).collect::<Vec<_>>(), vec![(0, 11), (16, 20)]);
    }
}

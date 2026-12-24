use hits::Hit;

use crate::rewritten::Rewritten;

const DECODING_ROUNDS: usize = 2;
const LONGEST_ENTITY: usize = 10;
const FEWEST_SPACED_CHARACTERS: usize = 4;
const FEWEST_CAPITALS_OF_SHOUTING: usize = 12;
const CAPITALS_PER_SMALL_LETTER: usize = 10;
const SPACES_BETWEEN_SPACED_WORDS: usize = 3;
const FULLWIDTH_OFFSET: u32 = 0xfee0;
const PERCENT_ENCODED_BYTE_LENGTH: usize = 3;
const ESCAPED_UNIT_LENGTH: usize = 6;
const NAMED_ENTITIES: &[(&str, char)] = &[
    ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("nbsp", ' '), ("commat", '@'), ("hyphen", '-'), ("ndash", '-'), ("rsquo", '\''), ("lsquo", '\''),
    ("aacute", 'á'), ("agrave", 'à'), ("acirc", 'â'), ("atilde", 'ã'), ("auml", 'ä'), ("aring", 'å'), ("aelig", 'æ'), ("ccedil", 'ç'), ("eacute", 'é'), ("egrave", 'è'),
    ("ecirc", 'ê'), ("euml", 'ë'), ("iacute", 'í'), ("igrave", 'ì'), ("icirc", 'î'), ("iuml", 'ï'), ("ntilde", 'ñ'), ("oacute", 'ó'), ("ograve", 'ò'), ("ocirc", 'ô'),
    ("otilde", 'õ'), ("ouml", 'ö'), ("oslash", 'ø'), ("szlig", 'ß'), ("uacute", 'ú'), ("ugrave", 'ù'), ("ucirc", 'û'), ("uuml", 'ü'), ("yacute", 'ý'),
    ("Aacute", 'Á'), ("Auml", 'Ä'), ("Aring", 'Å'), ("Ccedil", 'Ç'), ("Eacute", 'É'), ("Iacute", 'Í'), ("Ntilde", 'Ñ'), ("Oacute", 'Ó'), ("Ouml", 'Ö'), ("Oslash", 'Ø'), ("Uacute", 'Ú'), ("Uuml", 'Ü'),
];
const LOOKALIKES: &[(char, char)] = &[
    ('а', 'a'), ('в', 'b'), ('е', 'e'), ('к', 'k'), ('м', 'm'), ('н', 'h'), ('о', 'o'), ('р', 'p'), ('с', 'c'), ('т', 't'), ('у', 'y'), ('х', 'x'), ('і', 'i'), ('ј', 'j'), ('ѕ', 's'), ('ԁ', 'd'), ('ɡ', 'g'),
    ('А', 'A'), ('В', 'B'), ('Е', 'E'), ('К', 'K'), ('М', 'M'), ('Н', 'H'), ('О', 'O'), ('Р', 'P'), ('С', 'C'), ('Т', 'T'), ('У', 'Y'), ('Х', 'X'), ('І', 'I'), ('Ј', 'J'), ('Ѕ', 'S'),
    ('α', 'a'), ('ε', 'e'), ('ι', 'i'), ('ν', 'v'), ('ο', 'o'), ('ρ', 'p'), ('Α', 'A'), ('Β', 'B'), ('Ε', 'E'), ('Η', 'H'), ('Ι', 'I'), ('Κ', 'K'), ('Μ', 'M'), ('Ν', 'N'), ('Ο', 'O'), ('Ρ', 'P'), ('Τ', 'T'), ('Χ', 'X'), ('Ζ', 'Z'),
];
const COMPOSED: &[(char, &str, &str)] = &[
    ('\u{300}', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
    ('\u{301}', "aeiouyAEIOUYcnszCNSZlLrR", "áéíóúýÁÉÍÓÚÝćńśźĆŃŚŹĺĹŕŔ"),
    ('\u{302}', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
    ('\u{303}', "anoANOiuIU", "ãñõÃÑÕĩũĨŨ"),
    ('\u{304}', "aeiouAEIOU", "āēīōūĀĒĪŌŪ"),
    ('\u{306}', "agAG", "ăğĂĞ"),
    ('\u{307}', "zZeEI", "żŻėĖİ"),
    ('\u{308}', "aeiouyAEIOUY", "äëïöüÿÄËÏÖÜŸ"),
    ('\u{30a}', "aAuU", "åÅůŮ"),
    ('\u{30b}', "ouOU", "őűŐŰ"),
    ('\u{30c}', "cszerndCSZERND", "čšžěřňďČŠŽĚŘŇĎ"),
    ('\u{327}', "csCStT", "çşÇŞţŢ"),
    ('\u{328}', "aeAE", "ąęĄĘ"),
];

fn percent_encoded_character(text: &str) -> Option<(char, usize)> {
    let byte_at = |place: usize| {
        let encoded = text.as_bytes().get(place * PERCENT_ENCODED_BYTE_LENGTH..(place + 1) * PERCENT_ENCODED_BYTE_LENGTH)?;
        let digit = |byte: u8| (byte as char).to_digit(16);
        (encoded[0] == b'%').then_some(())?;
        Some((digit(encoded[1])? * 16 + digit(encoded[2])?) as u8)
    };
    let first = byte_at(0)?;
    let length = match first {
        b'\n' | b'\r' | b'\t' | 0x20..=0x7e => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let bytes: Vec<u8> = (0..length).map(byte_at).collect::<Option<Vec<u8>>>()?;
    let character = std::str::from_utf8(&bytes).ok()?.chars().next()?;
    Some((character, length * PERCENT_ENCODED_BYTE_LENGTH))
}

pub fn is_readable(character: char) -> bool {
    !character.is_control() || character.is_whitespace()
}

fn entity_character(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(LONGEST_ENTITY + 1).position(|byte| byte == b';')?;
    let name = text.get(1..end)?;
    let character = match name.strip_prefix('#') {
        Some(number) => {
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?).filter(|character| is_readable(*character))?
        }
        None => NAMED_ENTITIES.iter().find(|(known, _)| *known == name)?.1,
    };
    Some((character, end + 1))
}

fn escaped_character(text: &str) -> Option<(char, usize)> {
    let unit_at = |at: usize| {
        let digits = text.get(at..at + ESCAPED_UNIT_LENGTH)?.strip_prefix("\\u")?;
        digits.bytes().all(|byte| byte.is_ascii_hexdigit()).then(|| u16::from_str_radix(digits, 16).ok()).flatten()
    };
    let first = unit_at(0)?;
    let (units, length) = if (0xd800..0xdc00).contains(&first) { (vec![first, unit_at(ESCAPED_UNIT_LENGTH)?], 2 * ESCAPED_UNIT_LENGTH) } else { (vec![first], ESCAPED_UNIT_LENGTH) };
    let character = char::decode_utf16(units).next()?.ok()?;
    is_readable(character).then_some((character, length))
}

fn decoded(text: &str) -> Rewritten {
    let mut rewritten = Rewritten::with_capacity(text.len());
    let is_form_encoded = !text.contains(char::is_whitespace) && text.bytes().enumerate().any(|(at, byte)| byte == b'%' && percent_encoded_character(&text[at..]).is_some());
    let mut kept_from = 0;
    let mut at = 0;
    while let Some(ahead) = text[at..].find(['%', '&', '\\', '+']) {
        let start = at + ahead;
        let rest = &text[start..];
        let found = match rest.as_bytes()[0] {
            b'%' => percent_encoded_character(rest),
            b'&' => entity_character(rest),
            b'\\' => escaped_character(rest),
            _ => is_form_encoded.then_some((' ', 1)),
        };
        at = start + 1;
        if let Some((character, length)) = found {
            rewritten.keep(&text[kept_from..start]);
            rewritten.replace((start, start + length), character.encode_utf8(&mut [0; 4]));
            at = start + length;
            kept_from = at;
        }
    }
    rewritten.keep(&text[kept_from..]);
    rewritten
}

fn is_wide_word_character(character: char) -> bool {
    matches!(character, '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ')
}

fn is_word_like(character: Option<char>) -> bool {
    character.is_some_and(|character| character.is_ascii_alphanumeric() || is_wide_word_character(character))
}

fn latin_lookalike(character: char) -> Option<char> {
    LOOKALIKES.iter().find(|(lookalike, _)| *lookalike == character).map(|(_, latin)| *latin)
}

fn composed(base: char, mark: char) -> Option<char> {
    let (_, bases, accented) = COMPOSED.iter().find(|(known, _, _)| *known == mark)?;
    accented.chars().nth(bases.chars().position(|known| known == base)?)
}

fn mixed_script_words(characters: &[(usize, char)]) -> Vec<bool> {
    let mut is_mixed = vec![false; characters.len()];
    let mut at = 0;
    while at < characters.len() {
        let length = characters[at..].iter().take_while(|(_, character)| character.is_alphabetic()).count();
        let word = &characters[at..at + length];
        let has_latin = word.iter().any(|(_, character)| character.is_ascii());
        if has_latin && word.iter().all(|(_, character)| character.is_ascii() || latin_lookalike(*character).is_some()) {
            is_mixed[at..at + length].fill(true);
        }
        at += length.max(1);
    }
    is_mixed
}

fn plain_character(previous: Option<char>, character: char, next: Option<char>, is_in_mixed_word: bool) -> Option<Option<char>> {
    match character {
        '\u{ad}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => Some(None),
        '\u{200c}' | '\u{200d}' if is_word_like(previous) => Some(None),
        '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => Some(Some(' ')),
        '\u{2010}'..='\u{2013}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' => Some(Some('-')),
        '\u{2018}'..='\u{201b}' | '\u{2032}' | '\u{2bc}' => Some(Some('\'')),
        '\u{201c}'..='\u{201f}' | '\u{2033}' => Some(Some('"')),
        '！'..='～' if is_wide_word_character(character) || is_word_like(previous) || is_word_like(next) => Some(char::from_u32(character as u32 - FULLWIDTH_OFFSET)),
        _ if is_in_mixed_word => latin_lookalike(character).map(Some),
        _ => None,
    }
}

fn with_plain_characters(text: &str) -> Rewritten {
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    let is_mixed = mixed_script_words(&characters);
    let mut rewritten = Rewritten::with_capacity(text.len());
    let mut at = 0;
    while at < characters.len() {
        let (start, character) = characters[at];
        let next = characters.get(at + 1).map(|&(_, next)| next);
        let end = start + character.len_utf8();
        if let Some(accented) = next.and_then(|mark| composed(character, mark)) {
            rewritten.replace((start, end + next.map_or(0, char::len_utf8)), accented.encode_utf8(&mut [0; 4]));
            at += 2;
            continue;
        }
        let previous = at.checked_sub(1).map(|before| characters[before].1);
        match plain_character(previous, character, next, is_mixed[at]) {
            Some(Some(plain)) => rewritten.replace((start, end), plain.encode_utf8(&mut [0; 4])),
            Some(None) => rewritten.replace((start, end), ""),
            None => rewritten.keep(&text[start..end]),
        }
        at += 1;
    }
    rewritten
}

fn spaced_run(characters: &[(usize, char)]) -> usize {
    let is_single = |at: usize| characters.get(at).is_some_and(|(_, character)| !character.is_whitespace());
    let spaces_from = |at: usize| characters.get(at..).map_or(0, |rest| rest.iter().take_while(|(_, character)| *character == ' ').count());
    let mut end = 0;
    let mut at = 0;
    while is_single(at) {
        if is_single(at + 1) {
            let is_last = matches!(characters[at + 1].1, ',' | '.' | ';' | ':' | ')' | '"' | '\'') && !is_single(at + 2);
            return if is_last { at + 1 } else { end };
        }
        end = at + 1;
        match spaces_from(at + 1) {
            spaces @ (1 | SPACES_BETWEEN_SPACED_WORDS) => at += 1 + spaces,
            _ => break,
        }
    }
    end
}

fn without_letter_spacing(text: &str) -> Rewritten {
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    let mut rewritten = Rewritten::with_capacity(text.len());
    let mut at = 0;
    while at < characters.len() {
        let starts_a_word = at == 0 || !characters[at - 1].1.is_alphanumeric();
        let length = if starts_a_word { spaced_run(&characters[at..]) } else { 0 };
        let run = &characters[at..at + length];
        if run.iter().filter(|(_, character)| character.is_alphanumeric()).count() < FEWEST_SPACED_CHARACTERS {
            let (start, character) = characters[at];
            rewritten.keep(&text[start..start + character.len_utf8()]);
            at += 1;
            continue;
        }
        let mut place = 0;
        while place < run.len() {
            let (start, character) = run[place];
            let spaces = run[place..].iter().take_while(|(_, character)| *character == ' ').count();
            match spaces {
                0 => {
                    rewritten.keep(&text[start..start + character.len_utf8()]);
                    place += 1;
                }
                1 => {
                    rewritten.replace((start, start + 1), "");
                    place += 1;
                }
                _ => {
                    rewritten.replace((start, start + spaces), " ");
                    place += spaces;
                }
            }
        }
        at += length;
    }
    rewritten
}

fn is_letter_spaced(text: &str) -> bool {
    let bytes = text.as_bytes();
    let is_spaced = |window: &[u8]| window[0] != b' ' && window[1] == b' ' && window[2] != b' ' && window[3] == b' ' && window[4] != b' ';
    bytes.windows(5).any(is_spaced)
}

fn is_shouting(text: &str) -> bool {
    let capitals = text.chars().filter(|character| character.is_uppercase()).count();
    let small = text.chars().filter(|character| character.is_lowercase()).count();
    capitals >= FEWEST_CAPITALS_OF_SHOUTING && capitals > small * CAPITALS_PER_SMALL_LETTER
}

fn without_shouting(text: &str) -> Rewritten {
    let mut rewritten = Rewritten::with_capacity(text.len());
    let mut at = 0;
    while let Some(character) = text[at..].chars().next() {
        let word_end = at + text[at..].find(|character: char| !(character.is_alphanumeric() || character == '_')).unwrap_or(text.len() - at);
        let word = &text[at..word_end];
        if word.is_empty() {
            rewritten.keep(&text[at..at + character.len_utf8()]);
            at += character.len_utf8();
            continue;
        }
        if word.chars().all(char::is_alphabetic) && word.chars().nth(1).is_some() {
            for (offset, letter) in word.char_indices() {
                let start = at + offset;
                rewritten.replace((start, start + letter.len_utf8()), &letter.to_lowercase().to_string());
            }
        } else {
            rewritten.keep(word);
        }
        at = word_end;
    }
    rewritten
}

pub struct Readable {
    layers: Vec<Rewritten>,
}

impl Readable {
    pub fn of(text: &str) -> Option<Readable> {
        let mut readable = Readable { layers: Vec::new() };
        for _ in 0..DECODING_ROUNDS {
            if readable.text(text).bytes().any(|byte| matches!(byte, b'%' | b'&' | b'\\')) {
                readable.add(decoded(readable.text(text)));
            }
        }
        if !readable.text(text).is_ascii() {
            readable.add(with_plain_characters(readable.text(text)));
        }
        if is_letter_spaced(readable.text(text)) {
            readable.add(without_letter_spacing(readable.text(text)));
        }
        if is_shouting(readable.text(text)) {
            readable.add(without_shouting(readable.text(text)));
        }
        (!readable.layers.is_empty()).then_some(readable)
    }

    fn add(&mut self, layer: Rewritten) {
        if layer.is_changed() {
            self.layers.push(layer);
        }
    }

    pub fn text<'text>(&'text self, original: &'text str) -> &'text str {
        self.layers.last().map_or(original, |layer| &layer.text)
    }

    pub fn to_original(&self, hit: Hit) -> Hit {
        let (start, end) = self.layers.iter().rev().fold((hit.start, hit.end), |(start, end), layer| layer.to_original(start, end));
        Hit { start, end, ..hit }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        Readable::of(text).map_or(text.to_string(), |readable| readable.text(text).to_string())
    }

    fn original_of(text: &str, value: &str) -> String {
        let readable = Readable::of(text).unwrap();
        let start = readable.text(text).find(value).unwrap();
        let hit = readable.to_original(Hit { start, end: start + value.len(), entity: String::new(), score: 1.0, detector: String::new() });
        text[hit.start..hit.end].to_string()
    }

    #[test]
    fn undoes_each_disguise_and_finds_the_value_in_the_original() {
        for (text, value, original) in [
            ("name=Jos%C3%A9%20O%27Neil&x=1", "José O'Neil", "Jos%C3%A9%20O%27Neil"),
            ("name=Ada+Okafor%2C", "Ada Okafor", "Ada+Okafor"),
            ("n=Ada%2520Okafor.", "Ada Okafor", "Ada%2520Okafor"),
            ("<b>Jos&#xE9;&nbsp;O&#39;Neil</b>", "José O'Neil", "Jos&#xE9;&nbsp;O&#39;Neil"),
            ("for Zuzana Petrovi\\u0107: hi", "Petrović", "Petrovi\\u0107"),
            ("to pai\u{ad}ge@cli\u{200b}nic.net now", "paige@clinic.net", "pai\u{ad}ge@cli\u{200b}nic.net"),
            ("ssn 536\u{2011}22\u{2011}8814", "536-22-8814", "536\u{2011}22\u{2011}8814"),
            ("SSN　５３６－２２－８８１４", "536-22-8814", "５３６－２２－８８１４"),
            ("by Sеrgеi Nоwiсki today", "Sergei Nowicki", "Sеrgеi Nоwiсki"),
            ("Jose\u{301} came", "José", "Jose\u{301}"),
            ("call A d a   O k a f o r now", "Ada Okafor", "A d a   O k a f o r"),
            ("city=Y a k i m a, zip=(9 8 9 9 3)", "Yakima", "Y a k i m a"),
            ("CALLED GUADALUPE PEÑA AT 536-22-8814", "guadalupe peña", "GUADALUPE PEÑA"),
            ("ssn 5 3 6 - 2 2 - 8 8 1 4", "536-22-8814", "5 3 6 - 2 2 - 8 8 1 4"),
        ] {
            assert_eq!(original_of(text, value), original, "{text} reads {}", read(text));
        }
    }

    #[test]
    fn leaves_ordinary_text_as_it_is() {
        for text in ["100% sure, A&B; C:\\users\\ada", "a + b % c", "%zz %C3 &unknown; \\u12", "Татьяна Морозова", "请给李娜，电话", "Zoë Petrović", "- - [22/Dec/2026]", "x y z", "plan A B C then D"] {
            assert!(Readable::of(text).is_none(), "{text} reads {}", read(text));
        }
    }
}

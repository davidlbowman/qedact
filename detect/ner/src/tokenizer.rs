use crate::tables::{in_ranges, BASES_WITHOUT_MARKS, NONSPACING_MARKS, CONTROLS_FORMATS_AND_PRIVATE_USE, PUNCTUATION};
use std::collections::HashMap;

pub const SPECIAL_TOKENS: usize = 2;
const LONGEST_KNOWN_WORD: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: u32,
    pub start: usize,
    pub end: usize,
    pub continues_word: bool,
}

pub struct Tokenizer {
    ids_by_entry: HashMap<String, u32>,
    entry_lengths: Vec<usize>,
    longest_entry: usize,
    uncased: bool,
    unknown: u32,
    sequence_start: u32,
    sequence_end: u32,
}

#[derive(Clone, Copy)]
struct NormalizedChar {
    character: char,
    start: usize,
    end: usize,
}

impl Tokenizer {
    pub fn new(vocabulary: &str) -> Result<Tokenizer, String> {
        let mut ids_by_entry = HashMap::new();
        let mut entry_lengths = Vec::new();
        let mut uncased = true;
        for (id, line) in vocabulary.lines().enumerate() {
            let entry = line.trim_end_matches('\r');
            let special = entry.starts_with('[');
            if !special && entry.starts_with(|first: char| first.is_ascii_uppercase()) {
                uncased = false;
            }
            entry_lengths.push(entry.chars().count());
            ids_by_entry.insert(entry.to_string(), id as u32);
        }
        let id = |entry: &str| ids_by_entry.get(entry).copied().ok_or(format!("the vocabulary has no {entry}"));
        let (unknown, sequence_start, sequence_end) = (id("[UNK]")?, id("[CLS]")?, id("[SEP]")?);
        let longest_entry = entry_lengths.iter().copied().max().unwrap_or(0);
        Ok(Tokenizer { ids_by_entry, entry_lengths, longest_entry, uncased, unknown, sequence_start, sequence_end })
    }

    pub fn tokenize(&self, text: &str) -> Vec<Piece> {
        let normalized = self.normalize(text);
        let mut pieces = Vec::new();
        let mut start = 0;
        for end in 0..=normalized.len() {
            let ends_word = end == normalized.len() || normalized[end].character == ' ' || is_punctuation(normalized[end].character);
            if !ends_word {
                continue;
            }
            if start < end {
                self.word_pieces(text, &normalized[start..end], &mut pieces);
            }
            if end < normalized.len() && normalized[end].character != ' ' {
                self.word_pieces(text, &normalized[end..end + 1], &mut pieces);
            }
            start = end + 1;
        }
        pieces
    }

    pub fn sequence(&self, pieces: &[Piece]) -> Vec<u32> {
        let mut ids = Vec::with_capacity(pieces.len() + SPECIAL_TOKENS);
        ids.push(self.sequence_start);
        ids.extend(pieces.iter().map(|piece| piece.id));
        ids.push(self.sequence_end);
        ids
    }

    fn normalize(&self, text: &str) -> Vec<NormalizedChar> {
        let mut normalized = Vec::with_capacity(text.len());
        for (start, character) in text.char_indices() {
            let end = start + character.len_utf8();
            if character == '\0' || character == '\u{FFFD}' || is_control(character) {
                continue;
            }
            if is_whitespace(character) {
                normalized.push(NormalizedChar { character: ' ', start, end });
            } else if is_cjk(character) {
                normalized.push(NormalizedChar { character: ' ', start, end });
                normalized.push(NormalizedChar { character, start, end });
                normalized.push(NormalizedChar { character: ' ', start, end });
            } else if self.uncased {
                let base = strip_accent(character);
                if in_ranges(NONSPACING_MARKS, base) {
                    continue;
                }
                for lower in base.to_lowercase() {
                    normalized.push(NormalizedChar { character: lower, start, end });
                }
            } else {
                normalized.push(NormalizedChar { character, start, end });
            }
        }
        normalized
    }

    fn word_pieces(&self, text: &str, word: &[NormalizedChar], pieces: &mut Vec<Piece>) {
        let unknown_word = Piece { id: self.unknown, start: word[0].start, end: word[word.len() - 1].end, continues_word: false };
        if word.len() > LONGEST_KNOWN_WORD {
            pieces.push(unknown_word);
            return;
        }
        let first = pieces.len();
        let mut start = 0;
        let mut entry = String::new();
        while start < word.len() {
            let mut end = word.len().min(start + self.longest_entry);
            let mut found = None;
            entry.clear();
            if start > 0 {
                entry.push_str("##");
            }
            entry.extend(word[start..end].iter().map(|normalized| normalized.character));
            while start < end {
                if let Some(&id) = self.ids_by_entry.get(&entry) {
                    found = Some(id);
                    break;
                }
                entry.pop();
                end -= 1;
            }
            let Some(id) = found else {
                pieces.truncate(first);
                pieces.push(unknown_word);
                return;
            };
            let (from, to) = (word[start].start, word[end - 1].end);
            let continues_word = id != self.unknown && self.entry_lengths[id as usize] != text[from..to].chars().count();
            pieces.push(Piece { id, start: from, end: to, continues_word });
            start = end;
        }
    }
}

fn strip_accent(character: char) -> char {
    let code = character as u32;
    match BASES_WITHOUT_MARKS.binary_search_by(|&(from, _)| from.cmp(&code)) {
        Ok(found) => char::from_u32(BASES_WITHOUT_MARKS[found].1).unwrap_or(character),
        Err(_) => character,
    }
}

fn is_control(character: char) -> bool {
    match character {
        '\t' | '\n' | '\r' => false,
        _ if (character as u32) < 0x20 || character == '\u{7F}' => true,
        _ => in_ranges(CONTROLS_FORMATS_AND_PRIVATE_USE, character),
    }
}

fn is_whitespace(character: char) -> bool {
    matches!(character, '\t'..='\r' | ' ' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn is_punctuation(character: char) -> bool {
    character.is_ascii_punctuation() || (!character.is_ascii() && in_ranges(PUNCTUATION, character))
}

fn is_cjk(character: char) -> bool {
    matches!(character as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B920..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOCABULARY: &str = "[PAD]\n[UNK]\n[CLS]\n[SEP]\nhel\n##lo\nhello\nworld\n,\n!\ncafe\n##s\nis\n##tan\n##bul\n東\n京\n";

    fn ids(tokenizer: &Tokenizer, text: &str) -> Vec<(u32, usize, usize)> {
        tokenizer.tokenize(text).iter().map(|piece| (piece.id, piece.start, piece.end)).collect()
    }

    #[test]
    fn splits_words_and_punctuation() {
        let tokenizer = Tokenizer::new(VOCABULARY).unwrap();
        assert!(tokenizer.uncased);
        assert_eq!(ids(&tokenizer, "hello, world!"), vec![(6, 0, 5), (8, 5, 6), (7, 7, 12), (9, 12, 13)]);
        assert_eq!(ids(&tokenizer, ""), vec![]);
        assert_eq!(ids(&tokenizer, " \t\n "), vec![]);
    }

    #[test]
    fn matches_the_longest_entry_first() {
        let tokenizer = Tokenizer::new(VOCABULARY).unwrap();
        let pieces = tokenizer.tokenize("cafes xyz");
        assert_eq!(pieces.iter().map(|piece| piece.id).collect::<Vec<_>>(), vec![10, 11, 1]);
        assert_eq!((pieces[1].start, pieces[1].end, pieces[1].continues_word), (4, 5, true));
        assert_eq!((pieces[2].start, pieces[2].end, pieces[2].continues_word), (6, 9, false));
        assert!(!pieces[0].continues_word);
    }

    #[test]
    fn lowercases_and_strips_accents() {
        let tokenizer = Tokenizer::new(VOCABULARY).unwrap();
        assert_eq!(ids(&tokenizer, "İstanbul"), vec![(12, 0, 3), (13, 3, 6), (14, 6, 9)]);
        let pieces = tokenizer.tokenize("CAFÉS");
        assert_eq!(pieces.iter().map(|piece| (piece.id, piece.start, piece.end)).collect::<Vec<_>>(), vec![(10, 0, 5), (11, 5, 6)]);
        let pieces = tokenizer.tokenize("cafe\u{301}");
        assert_eq!(pieces.len(), 1);
        assert_eq!((pieces[0].start, pieces[0].end, pieces[0].continues_word), (0, 4, false));
    }

    #[test]
    fn drops_controls_and_splits_ideographs() {
        let tokenizer = Tokenizer::new(VOCABULARY).unwrap();
        let pieces = tokenizer.tokenize("hel\u{200D}lo\u{0}");
        assert_eq!(pieces.iter().map(|piece| (piece.id, piece.start, piece.end)).collect::<Vec<_>>(), vec![(6, 0, 8)]);
        assert!(pieces[0].continues_word);
        assert_eq!(ids(&tokenizer, "\u{FFFD}world\u{B}"), vec![(7, 3, 8)]);
        assert_eq!(ids(&tokenizer, "東京"), vec![(15, 0, 3), (16, 3, 6)]);
    }

    #[test]
    fn words_over_a_hundred_characters_are_unknown() {
        let tokenizer = Tokenizer::new(VOCABULARY).unwrap();
        let word = "hello".repeat(21);
        assert_eq!(ids(&tokenizer, &word), vec![(1, 0, 105)]);
    }

    #[test]
    fn cased_vocabulary_keeps_case() {
        let tokenizer = Tokenizer::new("[PAD]\n[UNK]\n[CLS]\n[SEP]\nHello\n##é\nh\n").unwrap();
        assert!(!tokenizer.uncased);
        assert_eq!(ids(&tokenizer, "Hello hé"), vec![(4, 0, 5), (6, 6, 7), (5, 7, 9)]);
    }
}

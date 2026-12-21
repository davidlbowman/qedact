//! BERT's WordPiece tokenizer, as Hugging Face's `BertTokenizerFast` runs it, keeping the byte
//! offsets of every piece in the original text.
//!
//! Text is cleaned (controls, NUL and U+FFFD dropped, whitespace made spaces), CJK ideographs are
//! split apart, and for an uncased vocabulary accents are stripped (NFD, then nonspacing marks
//! dropped) and letters lowercased. Words split at whitespace and around each punctuation mark,
//! and WordPiece matches each word's longest known prefix, then `##` continuations.

use crate::tables::{BASES, NONSPACING_MARKS, OTHER, PUNCTUATION};
use std::collections::HashMap;

/// Words longer than this, in characters, become one `[UNK]`.
const LONGEST_WORD: usize = 100;

/// A piece of text that has an id in the vocabulary.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: u32,
    /// Byte offsets of the text it came from.
    pub start: usize,
    pub end: usize,
    /// Whether it continues a word, as Hugging Face's pipeline judges that: its vocabulary
    /// entry is a different number of characters from its text. An `[UNK]` never does.
    pub continues: bool,
}

pub struct Tokenizer {
    ids: HashMap<String, u32>,
    /// Each id's length in characters.
    lengths: Vec<usize>,
    /// The most characters in a vocabulary entry.
    longest: usize,
    uncased: bool,
    unk: u32,
    pub cls: u32,
    pub sep: u32,
}

/// A character of normalized text, and the bytes of the original that it came from.
#[derive(Clone, Copy)]
struct Normal {
    c: char,
    start: usize,
    end: usize,
}

impl Tokenizer {
    /// From `vocab.txt`, one entry per line. A vocabulary is uncased if no entry starts with an
    /// ASCII capital, other than special entries such as `[CLS]`.
    pub fn new(vocab: &str) -> Result<Tokenizer, String> {
        let mut ids = HashMap::new();
        let mut lengths = Vec::new();
        let mut uncased = true;
        for (id, line) in vocab.lines().enumerate() {
            let entry = line.trim_end_matches('\r');
            if !entry.starts_with('[') && entry.starts_with(|c: char| c.is_ascii_uppercase()) {
                uncased = false;
            }
            lengths.push(entry.chars().count());
            ids.insert(entry.to_string(), id as u32);
        }
        let id = |entry: &str| ids.get(entry).copied().ok_or(format!("the vocabulary has no {entry}"));
        let (unk, cls, sep) = (id("[UNK]")?, id("[CLS]")?, id("[SEP]")?);
        let longest = lengths.iter().copied().max().unwrap_or(0);
        Ok(Tokenizer { ids, lengths, longest, uncased, unk, cls, sep })
    }

    /// The WordPiece tokens of `text`, as `BertTokenizerFast` gives them, without `[CLS]` and `[SEP]`.
    pub fn tokenize(&self, text: &str) -> Vec<Piece> {
        let normal = self.normalize(text);
        let mut pieces = Vec::new();
        let mut start = 0;
        for i in 0..=normal.len() {
            let end_word = i == normal.len() || normal[i].c == ' ' || is_punctuation(normal[i].c);
            if !end_word {
                continue;
            }
            if start < i {
                self.word_pieces(text, &normal[start..i], &mut pieces);
            }
            if i < normal.len() && normal[i].c != ' ' {
                self.word_pieces(text, &normal[i..i + 1], &mut pieces);
            }
            start = i + 1;
        }
        pieces
    }

    fn normalize(&self, text: &str) -> Vec<Normal> {
        let mut out = Vec::with_capacity(text.len());
        for (start, c) in text.char_indices() {
            let end = start + c.len_utf8();
            if c == '\0' || c == '\u{FFFD}' || is_control(c) {
                continue;
            }
            if is_whitespace(c) {
                out.push(Normal { c: ' ', start, end });
            } else if is_cjk(c) {
                out.push(Normal { c: ' ', start, end });
                out.push(Normal { c, start, end });
                out.push(Normal { c: ' ', start, end });
            } else if self.uncased {
                let base = strip_accent(c);
                if in_ranges(NONSPACING_MARKS, base) {
                    continue;
                }
                for lower in base.to_lowercase() {
                    out.push(Normal { c: lower, start, end });
                }
            } else {
                out.push(Normal { c, start, end });
            }
        }
        out
    }

    /// Greedy longest-match-first WordPiece; a word with no full match is one `[UNK]`.
    fn word_pieces(&self, text: &str, word: &[Normal], out: &mut Vec<Piece>) {
        let whole = Piece { id: self.unk, start: word[0].start, end: word[word.len() - 1].end, continues: false };
        if word.len() > LONGEST_WORD {
            out.push(whole);
            return;
        }
        let first = out.len();
        let mut start = 0;
        while start < word.len() {
            let mut end = word.len().min(start + self.longest);
            let mut found = None;
            while start < end {
                let mut entry = String::new();
                if start > 0 {
                    entry.push_str("##");
                }
                entry.extend(word[start..end].iter().map(|n| n.c));
                if let Some(&id) = self.ids.get(&entry) {
                    found = Some(id);
                    break;
                }
                end -= 1;
            }
            let Some(id) = found else {
                out.truncate(first);
                out.push(whole);
                return;
            };
            let (from, to) = (word[start].start, word[end - 1].end);
            let continues = id != self.unk && self.lengths[id as usize] != text[from..to].chars().count();
            out.push(Piece { id, start: from, end: to, continues });
            start = end;
        }
    }
}

/// What NFD leaves of a character once its marks are dropped, if that is one character.
fn strip_accent(c: char) -> char {
    let code = c as u32;
    match BASES.binary_search_by(|&(from, _)| from.cmp(&code)) {
        Ok(i) => char::from_u32(BASES[i].1).unwrap_or(c),
        Err(_) => c,
    }
}

pub(crate) fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let code = c as u32;
    ranges
        .binary_search_by(|&(low, high)| {
            if high < code {
                std::cmp::Ordering::Less
            } else if low > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// Controls, formats and private use (Unicode's C* categories), but for tab and line breaks.
fn is_control(c: char) -> bool {
    match c {
        '\t' | '\n' | '\r' => false,
        _ if (c as u32) < 0x20 || c == '\u{7F}' => true,
        _ => in_ranges(OTHER, c),
    }
}

/// Unicode's White_Space, as Rust's `char::is_whitespace` has it.
fn is_whitespace(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_ascii() && in_ranges(PUNCTUATION, c))
}

/// The CJK Unified Ideographs blocks, which BERT treats as one word each.
fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B920..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOCAB: &str = "[PAD]\n[UNK]\n[CLS]\n[SEP]\nhel\n##lo\nhello\nworld\n,\n!\ncafe\n##s\nis\n##tan\n##bul\n東\n京\n";

    fn ids(tokenizer: &Tokenizer, text: &str) -> Vec<(u32, usize, usize)> {
        tokenizer.tokenize(text).iter().map(|p| (p.id, p.start, p.end)).collect()
    }

    #[test]
    fn splits_words_and_punctuation() {
        let t = Tokenizer::new(VOCAB).unwrap();
        assert!(t.uncased);
        assert_eq!(ids(&t, "hello, world!"), vec![(6, 0, 5), (8, 5, 6), (7, 7, 12), (9, 12, 13)]);
        assert_eq!(ids(&t, ""), vec![]);
        assert_eq!(ids(&t, " \t\n "), vec![]);
    }

    #[test]
    fn longest_match_first() {
        let t = Tokenizer::new(VOCAB).unwrap();
        let pieces = t.tokenize("cafes xyz");
        assert_eq!(pieces.iter().map(|p| p.id).collect::<Vec<_>>(), vec![10, 11, 1]);
        assert_eq!((pieces[1].start, pieces[1].end, pieces[1].continues), (4, 5, true));
        assert_eq!((pieces[2].start, pieces[2].end, pieces[2].continues), (6, 9, false));
        assert!(!pieces[0].continues);
    }

    #[test]
    fn lowercases_and_strips_accents() {
        let t = Tokenizer::new(VOCAB).unwrap();
        // "İ" decomposes to I and a dot above; "é" to e and an acute.
        assert_eq!(ids(&t, "İstanbul"), vec![(12, 0, 3), (13, 3, 6), (14, 6, 9)]);
        let pieces = t.tokenize("CAFÉS");
        assert_eq!(pieces.iter().map(|p| (p.id, p.start, p.end)).collect::<Vec<_>>(), vec![(10, 0, 5), (11, 5, 6)]);
        // A combining accent is dropped with its bytes.
        let pieces = t.tokenize("cafe\u{301}");
        assert_eq!(pieces.len(), 1);
        assert_eq!((pieces[0].start, pieces[0].end, pieces[0].continues), (0, 4, false));
    }

    #[test]
    fn cleans_text() {
        let t = Tokenizer::new(VOCAB).unwrap();
        // Controls and formats vanish without splitting the word; the span covers them.
        let pieces = t.tokenize("hel\u{200D}lo\u{0}");
        assert_eq!(pieces.iter().map(|p| (p.id, p.start, p.end)).collect::<Vec<_>>(), vec![(6, 0, 8)]);
        // Its text has one more character than "hello", so it seems to continue a word.
        assert!(pieces[0].continues);
        assert_eq!(ids(&t, "\u{FFFD}world\u{B}"), vec![(7, 3, 8)]);
        // Ideographs are words of their own.
        assert_eq!(ids(&t, "東京"), vec![(15, 0, 3), (16, 3, 6)]);
    }

    #[test]
    fn long_words_are_unknown() {
        let t = Tokenizer::new(VOCAB).unwrap();
        let word = "hello".repeat(21);
        assert_eq!(ids(&t, &word), vec![(1, 0, 105)]);
    }

    #[test]
    fn cased_vocabulary_keeps_case() {
        let t = Tokenizer::new("[PAD]\n[UNK]\n[CLS]\n[SEP]\nHello\n##é\nh\n").unwrap();
        assert!(!t.uncased);
        assert_eq!(ids(&t, "Hello hé"), vec![(4, 0, 5), (6, 6, 7), (5, 7, 9)]);
    }
}

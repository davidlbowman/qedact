//! Cheap facts about a text, gathered in one pass, that rule recognizers out before any regex runs.

pub struct Facts {
    /// Which bytes occur, ASCII letters folded to lower case.
    bytes: [bool; 256],
    /// Whether the text may hold a digit: an ASCII one, or any character past ASCII.
    pub has_digit: bool,
    /// The text with ASCII letters in lower case, for word tests.
    lower: Vec<u8>,
}

impl Facts {
    pub fn of(text: &str) -> Facts {
        let mut bytes = [false; 256];
        let mut lower = Vec::with_capacity(text.len());
        for &b in text.as_bytes() {
            let l = b.to_ascii_lowercase();
            bytes[l as usize] = true;
            lower.push(l);
        }
        // `\d` takes digits past ASCII too, which hide among the bytes past ASCII.
        let has_digit = (b'0'..=b'9').chain(0x80..=0xFF).any(|d| bytes[d as usize]);
        Facts { bytes, has_digit, lower }
    }

    /// Whether the byte occurs; a letter in either case.
    pub fn has_byte(&self, b: u8) -> bool {
        self.bytes[b.to_ascii_lowercase() as usize]
    }

    /// Whether `word`, in lower case, occurs in any case.
    pub fn contains_word(&self, word: &str) -> bool {
        let w = word.as_bytes();
        if w.is_empty() {
            return true;
        }
        if !self.bytes[w[0] as usize] {
            return false;
        }
        self.lower.windows(w.len()).any(|window| window == w)
    }
}

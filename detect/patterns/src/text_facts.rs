pub struct TextFacts {
    has_lowercased_byte: [bool; 256],
    pub may_have_digit: bool,
    lowercased: String,
}

impl TextFacts {
    pub fn of(text: &str) -> TextFacts {
        let mut has_lowercased_byte = [false; 256];
        let lowercased = text.to_ascii_lowercase();
        for &byte in lowercased.as_bytes() {
            has_lowercased_byte[byte as usize] = true;
        }
        let may_have_digit = (b'0'..=b'9').chain(0x80..=0xFF).any(|byte| has_lowercased_byte[byte as usize]);
        TextFacts { has_lowercased_byte, may_have_digit, lowercased }
    }

    pub fn has_byte(&self, byte: u8) -> bool {
        self.has_lowercased_byte[byte.to_ascii_lowercase() as usize]
    }

    pub fn contains_word(&self, word: &str) -> bool {
        let Some(&first) = word.as_bytes().first() else { return true };
        self.has_lowercased_byte[first as usize] && self.lowercased.contains(word)
    }
}

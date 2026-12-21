pub struct TextFacts {
    has_lowercased_byte: [bool; 256],
    pub has_digit: bool,
    lowercased: Vec<u8>,
}

impl TextFacts {
    pub fn of(text: &str) -> TextFacts {
        let mut has_lowercased_byte = [false; 256];
        let mut lowercased = Vec::with_capacity(text.len());
        for &byte in text.as_bytes() {
            let lower = byte.to_ascii_lowercase();
            has_lowercased_byte[lower as usize] = true;
            lowercased.push(lower);
        }
        let has_digit = (b'0'..=b'9').chain(0x80..=0xFF).any(|byte| has_lowercased_byte[byte as usize]);
        TextFacts { has_lowercased_byte, has_digit, lowercased }
    }

    pub fn has_byte(&self, byte: u8) -> bool {
        self.has_lowercased_byte[byte.to_ascii_lowercase() as usize]
    }

    pub fn contains_word(&self, word: &str) -> bool {
        let word = word.as_bytes();
        let Some(&first) = word.first() else { return true };
        self.has_lowercased_byte[first as usize] && self.lowercased.windows(word.len()).any(|window| window == word)
    }
}

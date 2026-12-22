use crate::json_shape::escape_for_literal;
use crate::stand_ins::{written, StandIns, TagForm};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Escaping {
    Plain,
    InsideJsonString,
}

#[derive(Clone, Debug, Default)]
pub struct Restoration {
    written_tags: Vec<(String, String)>,
}

impl Restoration {
    pub fn from_stand_ins(stand_ins: &StandIns) -> Restoration {
        let mut written_tags = Vec::new();
        for (tag, original) in stand_ins.originals_by_tag() {
            for form in [TagForm::Bracketed, TagForm::Bare] {
                written_tags.push((written(tag, form), original.clone()));
            }
        }
        written_tags.sort_by(|left, right| right.0.len().cmp(&left.0.len()).then(left.0.cmp(&right.0)));
        Restoration { written_tags }
    }

    pub fn is_empty(&self) -> bool {
        self.written_tags.is_empty()
    }

    fn tag_at(&self, text: &str, at: usize) -> Option<&(String, String)> {
        let first = text.as_bytes()[at];
        if first != b'[' && !first.is_ascii_uppercase() {
            return None;
        }
        self.written_tags.iter().find(|(tag, _)| text[at..].starts_with(tag.as_str()))
    }

    pub fn restore(&self, text: &str, escaping: Escaping) -> String {
        if self.is_empty() {
            return text.to_string();
        }
        let mut restored = String::with_capacity(text.len());
        let mut at = 0;
        let mut copied_to = 0;
        while at < text.len() {
            if let Some((tag, original)) = self.tag_at(text, at) {
                restored.push_str(&text[copied_to..at]);
                match escaping {
                    Escaping::Plain => restored.push_str(original),
                    Escaping::InsideJsonString => restored.push_str(&escape_for_literal(original)),
                }
                at += tag.len();
                copied_to = at;
            } else {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
        restored.push_str(&text[copied_to..]);
        restored
    }

    fn held_back_length(&self, text: &str) -> usize {
        let longest = self.written_tags.first().map_or(0, |(tag, _)| tag.len());
        let mut length = longest.saturating_sub(1).min(text.len());
        while length > 0 {
            let start = text.len() - length;
            if text.is_char_boundary(start) {
                let suffix = &text[start..];
                if self.written_tags.iter().any(|(tag, _)| tag.len() > suffix.len() && tag.starts_with(suffix)) {
                    return length;
                }
            }
            length -= 1;
        }
        0
    }
}

pub struct StreamRestorer {
    escaping: Escaping,
    pending: String,
}

impl StreamRestorer {
    pub fn new(escaping: Escaping) -> StreamRestorer {
        StreamRestorer { escaping, pending: String::new() }
    }

    pub fn push(&mut self, restoration: &Restoration, fragment: &str) -> String {
        self.pending.push_str(fragment);
        let held = restoration.held_back_length(&self.pending);
        let ready_end = self.pending.len() - held;
        let ready = restoration.restore(&self.pending[..ready_end], self.escaping);
        self.pending = self.pending[ready_end..].to_string();
        ready
    }

    pub fn finish(&mut self, restoration: &Restoration) -> String {
        let rest = restoration.restore(&self.pending, self.escaping);
        self.pending.clear();
        rest
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_ins::StandInKey;

    fn restoration_for(values: &[(&str, &str)]) -> (Restoration, Vec<String>) {
        let key = StandInKey::from_hex("000102030405060708090a0b0c0d0e0f").unwrap();
        let mut stand_ins = StandIns::new(&key);
        let tags = values.iter().map(|(entity, value)| stand_ins.tag_for(entity, value)).collect();
        (Restoration::from_stand_ins(&stand_ins), tags)
    }

    #[test]
    fn puts_originals_back_bracketed_or_bare_and_escapes_them_inside_json() {
        let (restoration, tags) = restoration_for(&[("PERSON", "Ada \"A\" Okafor")]);
        let reply = format!("Hello [{}], or {} for short.", tags[0], tags[0]);
        assert_eq!(restoration.restore(&reply, Escaping::Plain), "Hello Ada \"A\" Okafor, or Ada \"A\" Okafor for short.");
        assert_eq!(restoration.restore(&format!("{{\"to\":\"[{}]\"}}", tags[0]), Escaping::InsideJsonString), "{\"to\":\"Ada \\\"A\\\" Okafor\"}");
        assert_eq!(Restoration::default().restore("[PERSON_ABC123]", Escaping::Plain), "[PERSON_ABC123]");
    }

    #[test]
    fn restores_a_stand_in_split_across_stream_fragments() {
        let (restoration, tags) = restoration_for(&[("PERSON", "Maria Lopez"), ("US_SSN", "536-22-8814")]);
        let reply = format!("Dear [{}], your SSN [{}] is on file. Þ done", tags[0], tags[1]);
        for size in 1..=9 {
            let mut restorer = StreamRestorer::new(Escaping::Plain);
            let mut streamed = String::new();
            let characters: Vec<char> = reply.chars().collect();
            for fragment in characters.chunks(size) {
                streamed.push_str(&restorer.push(&restoration, &fragment.iter().collect::<String>()));
            }
            streamed.push_str(&restorer.finish(&restoration));
            assert_eq!(streamed, "Dear Maria Lopez, your SSN 536-22-8814 is on file. Þ done", "fragments of {size}");
        }
        let mut restorer = StreamRestorer::new(Escaping::Plain);
        assert_eq!(restorer.push(&restoration, "ends with [PERS"), "ends with ");
        assert!(restorer.has_pending());
        assert_eq!(restorer.finish(&restoration), "[PERS");
    }
}

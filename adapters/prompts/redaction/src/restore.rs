use crate::json_shape::escape_for_literal;
use crate::stand_ins::{written, StandIns, TagForm};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Escaping {
    Plain,
    InsideJsonString,
}

#[derive(Clone, Debug, Default)]
pub struct Restoration {
    plain: Vec<(Vec<u8>, Vec<u8>)>,
    inside_json_strings: Vec<(Vec<u8>, Vec<u8>)>,
}

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Restoration {
    pub fn from_stand_ins(stand_ins: &StandIns) -> Restoration {
        let mut plain = Vec::new();
        for (tag, original) in stand_ins.tags_and_originals() {
            for form in [TagForm::Bracketed, TagForm::Bare] {
                plain.push((written(&text_of(tag), form).into_bytes(), original.to_vec()));
            }
        }
        plain.sort_by(|left, right| right.0.len().cmp(&left.0.len()).then(left.0.cmp(&right.0)));
        let inside_json_strings = plain.iter().map(|(tag, original)| (tag.clone(), escape_for_literal(&text_of(original)).into_bytes())).collect();
        Restoration { plain, inside_json_strings }
    }

    pub fn is_empty(&self) -> bool {
        self.plain.is_empty()
    }

    fn tags(&self, escaping: Escaping) -> &[(Vec<u8>, Vec<u8>)] {
        match escaping {
            Escaping::Plain => &self.plain,
            Escaping::InsideJsonString => &self.inside_json_strings,
        }
    }

    pub fn restore(&self, text: &str, escaping: Escaping) -> String {
        text_of(&stand_ins::restore(self.tags(escaping), text.as_bytes(), false).0)
    }
}

pub struct StreamRestorer {
    escaping: Escaping,
    pending: Vec<u8>,
}

impl StreamRestorer {
    pub fn new(escaping: Escaping) -> StreamRestorer {
        StreamRestorer { escaping, pending: Vec::new() }
    }

    fn restore_pending(&mut self, restoration: &Restoration, more_follows: bool) -> String {
        let (ready, used) = stand_ins::restore(restoration.tags(self.escaping), &self.pending, more_follows);
        self.pending.drain(..used);
        text_of(&ready)
    }

    pub fn push(&mut self, restoration: &Restoration, fragment: &str) -> String {
        self.pending.extend_from_slice(fragment.as_bytes());
        self.restore_pending(restoration, true)
    }

    pub fn finish(&mut self, restoration: &Restoration) -> String {
        self.restore_pending(restoration, false)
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

    #[test]
    fn a_bare_stand_in_is_never_cut_where_another_could_start() {
        let entities = ["AGE", "CREDIT_CARD", "DATE_TIME", "EMAIL_ADDRESS", "FAX", "BANK_ACCOUNT"];
        let values: Vec<(&str, String)> = entities.iter().flat_map(|entity| (0..8).map(move |number| (*entity, format!("value {number}")))).collect();
        let borrowed: Vec<(&str, &str)> = values.iter().map(|(entity, value)| (*entity, value.as_str())).collect();
        let (restoration, tags) = restoration_for(&borrowed);
        for (tag, (_, value)) in tags.iter().zip(&values) {
            let mut restorer = StreamRestorer::new(Escaping::Plain);
            let mut streamed = restorer.push(&restoration, &format!("it is {tag}"));
            streamed.push_str(&restorer.push(&restoration, ", ok"));
            streamed.push_str(&restorer.finish(&restoration));
            assert_eq!(streamed, format!("it is {value}, ok"));
        }
    }
}

use crypto::hmac::Hmac;
use crypto::sha2::Sha256;
use engine::Hit;

use crate::json_shape::{decode_literal, ScalarKind};
use crate::scan::ScannedText;

const SHORTEST_KEY_BYTES: usize = 16;
const GENERATED_KEY_BYTES: usize = 32;

#[derive(Clone)]
pub struct StandInKey {
    bytes: Vec<u8>,
}

impl StandInKey {
    pub fn from_hex(text: &str) -> Result<StandInKey, String> {
        let bytes = hex::decode(text.trim()).ok_or("the stand-in key must be hex")?;
        if bytes.len() < SHORTEST_KEY_BYTES {
            return Err(format!("the stand-in key must be at least {SHORTEST_KEY_BYTES} bytes, {} hex digits", SHORTEST_KEY_BYTES * 2));
        }
        Ok(StandInKey { bytes })
    }

    pub fn generate() -> StandInKey {
        StandInKey { bytes: crypto::random::random_bytes(GENERATED_KEY_BYTES) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TagForm {
    Bracketed,
    Bare,
}

pub fn written(tag: &str, form: TagForm) -> String {
    match form {
        TagForm::Bracketed => format!("[{tag}]"),
        TagForm::Bare => tag.to_string(),
    }
}

fn normalized(value: &str) -> String {
    value.split_whitespace().collect::<Vec<&str>>().join(" ").to_lowercase()
}

pub struct StandIns<'key> {
    key: &'key StandInKey,
    taken: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)>,
}

impl<'key> StandIns<'key> {
    pub fn new(key: &'key StandInKey) -> StandIns<'key> {
        StandIns { key, taken: Vec::new() }
    }

    pub fn tag_for(&mut self, entity: &str, original: &str) -> String {
        let digest = Hmac::<Sha256>::mac_parts(&self.key.bytes, &[entity.as_bytes(), &[0], normalized(original).as_bytes()]);
        let digits = hex::encode(&digest).to_uppercase();
        let tag = stand_ins::tag_for(&mut self.taken, entity.as_bytes(), original.as_bytes(), digits.as_bytes());
        String::from_utf8_lossy(&tag).into_owned()
    }

    pub fn tags_and_originals(&self) -> impl Iterator<Item = (&[u8], &[u8])> {
        self.taken.iter().map(|(_, original, tag)| (tag.as_slice(), original.as_slice()))
    }
}

fn original_of(text: &str, scanned: &ScannedText, hit: &Hit) -> String {
    let raw = String::from_utf8_lossy(text.as_bytes().get(hit.start..hit.end).unwrap_or_default());
    match &scanned.shape {
        Some(shape) if shape.is_inside_text(hit.start, hit.end) => decode_literal(&raw),
        _ => raw.into_owned(),
    }
}

fn is_json_number(scanned: &ScannedText, hit: &Hit) -> bool {
    scanned.shape.as_ref().and_then(|shape| shape.scalar_at(hit.start, hit.end)).is_some_and(|scalar| scalar.kind == ScalarKind::Number)
}

pub fn replacements_named(text: &str, scanned: &ScannedText, replaced: &[&Hit], name: &mut dyn FnMut(&Hit, &str) -> String) -> Vec<(usize, usize, Vec<u8>)> {
    replaced
        .iter()
        .map(|hit| {
            let name = name(hit, &original_of(text, scanned, hit));
            let replacement = if is_json_number(scanned, hit) { format!("\"{name}\"") } else { name };
            (hit.start, hit.end, replacement.into_bytes())
        })
        .collect()
}

pub fn replacements(text: &str, scanned: &ScannedText, replaced: &[&Hit], stand_ins: &mut StandIns, form: TagForm) -> Vec<(usize, usize, Vec<u8>)> {
    replacements_named(text, scanned, replaced, &mut |hit, original| written(&stand_ins.tag_for(&hit.entity, original), form))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_shape::shape_of;

    fn key() -> StandInKey {
        StandInKey::from_hex(service_testing::STAND_IN_KEY_HEX).unwrap()
    }

    fn hit(start: usize, end: usize, entity: &str) -> Hit {
        Hit { start, end, entity: entity.to_string(), score: 0.9, detector: "test".to_string() }
    }

    #[test]
    fn the_same_value_gets_the_same_stand_in_on_every_turn_and_different_values_never_share_one() {
        let key = key();
        let mut first_turn = StandIns::new(&key);
        let mut second_turn = StandIns::new(&key);
        let maria = first_turn.tag_for("PERSON", "Maria Lopez");
        assert_eq!(second_turn.tag_for("PERSON", "maria  LOPEZ"), maria);
        assert!(maria.starts_with("PERSON_") && maria.len() == "PERSON_".len() + 6);
        assert_ne!(first_turn.tag_for("PERSON", "Ada Okafor"), maria);
        assert_ne!(first_turn.tag_for("LOCATION", "Maria Lopez"), maria);
        let other_key = StandInKey::from_hex("ffeeddccbbaa99887766554433221100").unwrap();
        assert_ne!(StandIns::new(&other_key).tag_for("PERSON", "Maria Lopez"), maria);
        assert!(StandInKey::from_hex("abcd").is_err());
    }

    #[test]
    fn spellings_of_one_value_keep_a_common_start_but_each_its_own_stand_in() {
        let key = key();
        let mut stand_ins = StandIns::new(&key);
        let first = stand_ins.tag_for("PERSON", "Maria Lopez");
        let shouted = stand_ins.tag_for("PERSON", "MARIA LOPEZ");
        assert!(shouted.starts_with(&first) && shouted.len() == first.len() + 2, "{first} {shouted}");
        assert_eq!(stand_ins.tag_for("PERSON", "Maria Lopez"), first);
    }

    #[test]
    fn stands_in_for_values_in_text_and_json_keeping_the_json_valid() {
        let key = key();
        let mut stand_ins = StandIns::new(&key);
        let text = r#"{"name": "Ada \"A\" Okafor", "mrn": 48213977}"#;
        let shape = shape_of(text, &|_| false);
        let scanned = ScannedText { hits: Vec::new(), shape };
        let name_start = text.find("Ada").unwrap();
        let name_end = text.find("Okafor").unwrap() + 6;
        let mrn_start = text.find("482").unwrap();
        let hits = [hit(name_start, name_end, "PERSON"), hit(mrn_start, mrn_start + 8, "MEDICAL_RECORD_NUMBER")];
        let replaced: Vec<&Hit> = hits.iter().collect();
        let pieces = replacements(text, &scanned, &replaced, &mut stand_ins, TagForm::Bracketed);
        let rewritten = String::from_utf8(splice::redact(text.as_bytes(), &pieces, b"<REDACTED>")).unwrap();
        let parsed = json::parse(&rewritten).unwrap();
        let person = stand_ins.tag_for("PERSON", "Ada \"A\" Okafor");
        assert_eq!(stand_ins.tags_and_originals().count(), 2);
        assert_eq!(parsed.get("name").and_then(|value| value.as_str()), Some(written(&person, TagForm::Bracketed).as_str()));
        assert!(parsed.get("mrn").and_then(|value| value.as_str()).is_some_and(|mrn| mrn.starts_with("[MEDICAL_RECORD_NUMBER_")));
        assert!(!rewritten.contains("Okafor") && !rewritten.contains("48213977"));
    }
}

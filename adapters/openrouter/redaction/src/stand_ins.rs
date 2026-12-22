use std::collections::HashMap;

use crypto::hmac::Hmac;
use crypto::sha2::Sha256;
use engine::{Hit, REDACTED};

use crate::json_shape::{decode_literal, ScalarKind};
use crate::scan::ScannedText;

const SHORTEST_KEY_BYTES: usize = 16;
const GENERATED_KEY_BYTES: usize = 32;
const SHORTEST_TAG_DIGITS: usize = 6;
const TAG_DIGITS_STEP: usize = 2;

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
        StandInKey { bytes: crypto::rng::random_bytes(GENERATED_KEY_BYTES) }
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

pub struct StandIns<'a> {
    key: &'a StandInKey,
    tags_by_value: HashMap<(String, String), String>,
    originals_by_tag: Vec<(String, String)>,
}

impl<'a> StandIns<'a> {
    pub fn new(key: &'a StandInKey) -> StandIns<'a> {
        StandIns { key, tags_by_value: HashMap::new(), originals_by_tag: Vec::new() }
    }

    pub fn tag_for(&mut self, entity: &str, original: &str) -> String {
        let value = (entity.to_string(), normalized(original));
        if let Some(tag) = self.tags_by_value.get(&value) {
            return tag.clone();
        }
        let digest = hex::encode(&Hmac::<Sha256>::mac_parts(&self.key.bytes, &[entity.as_bytes(), &[0], value.1.as_bytes()])).to_uppercase();
        let mut digits = SHORTEST_TAG_DIGITS;
        let mut tag = format!("{entity}_{}", &digest[..digits]);
        while self.originals_by_tag.iter().any(|(taken, _)| *taken == tag) && digits < digest.len() {
            digits = (digits + TAG_DIGITS_STEP).min(digest.len());
            tag = format!("{entity}_{}", &digest[..digits]);
        }
        self.tags_by_value.insert(value, tag.clone());
        self.originals_by_tag.push((tag.clone(), original.to_string()));
        tag
    }

    pub fn originals_by_tag(&self) -> &[(String, String)] {
        &self.originals_by_tag
    }
}

fn original_of(text: &str, scanned: &ScannedText, hit: &Hit) -> String {
    let raw = &text[hit.start..hit.end];
    match &scanned.shape {
        Some(shape) if shape.is_inside_text(hit.start, hit.end) => decode_literal(raw),
        _ => raw.to_string(),
    }
}

fn is_json_number(scanned: &ScannedText, hit: &Hit) -> bool {
    scanned.shape.as_ref().and_then(|shape| shape.scalar_at(hit.start, hit.end)).is_some_and(|scalar| scalar.kind == ScalarKind::Number)
}

pub fn stand_in(text: &str, scanned: &ScannedText, replaced: &[&Hit], stand_ins: &mut StandIns, form: TagForm) -> String {
    let pieces: Vec<(usize, usize, Vec<u8>)> = replaced
        .iter()
        .map(|hit| {
            let tag = written(&stand_ins.tag_for(&hit.entity, &original_of(text, scanned, hit)), form);
            let replacement = if is_json_number(scanned, hit) { format!("\"{tag}\"") } else { tag };
            (hit.start, hit.end, replacement.into_bytes())
        })
        .collect();
    String::from_utf8(splice::redact(text.as_bytes(), &pieces, REDACTED.as_bytes())).unwrap_or_else(|_| REDACTED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_shape::shape_of;

    fn key() -> StandInKey {
        StandInKey::from_hex("000102030405060708090a0b0c0d0e0f").unwrap()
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
        assert!(maria.starts_with("PERSON_") && maria.len() == "PERSON_".len() + SHORTEST_TAG_DIGITS);
        assert_ne!(first_turn.tag_for("PERSON", "Ada Okafor"), maria);
        assert_ne!(first_turn.tag_for("LOCATION", "Maria Lopez"), maria);
        let other_key = StandInKey::from_hex("ffeeddccbbaa99887766554433221100").unwrap();
        assert_ne!(StandIns::new(&other_key).tag_for("PERSON", "Maria Lopez"), maria);
        assert!(StandInKey::from_hex("abcd").is_err());
    }

    #[test]
    fn lengthens_a_tag_that_another_value_already_took() {
        let key = key();
        let mut stand_ins = StandIns::new(&key);
        let tag = stand_ins.tag_for("PERSON", "Maria Lopez");
        stand_ins.tags_by_value.clear();
        stand_ins.originals_by_tag[0].1 = "someone else".to_string();
        let again = stand_ins.tag_for("PERSON", "Maria Lopez");
        assert!(again.starts_with(&tag) && again.len() == tag.len() + TAG_DIGITS_STEP, "{tag} {again}");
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
        let rewritten = stand_in(text, &scanned, &replaced, &mut stand_ins, TagForm::Bracketed);
        let parsed = json::parse(&rewritten).unwrap();
        let person = stand_ins.originals_by_tag()[0].clone();
        assert_eq!(person.1, "Ada \"A\" Okafor");
        assert_eq!(parsed.get("name").and_then(|value| value.as_str()), Some(written(&person.0, TagForm::Bracketed).as_str()));
        assert!(parsed.get("mrn").and_then(|value| value.as_str()).is_some_and(|mrn| mrn.starts_with("[MEDICAL_RECORD_NUMBER_")));
        assert!(!rewritten.contains("Okafor") && !rewritten.contains("48213977"));
    }
}

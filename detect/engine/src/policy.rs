//! What qedact redacts and how it detects, read from a TOML file. See `qedact/qedact.toml`.

use json::Value;
use regex::{Regex, RegexSet};

/// A name model, and how its labels map to entities.
#[derive(Clone, Debug)]
pub struct Model {
    pub name: String,
    /// Its folder, with `config.json`, `vocab.txt` and `model.safetensors`.
    pub path: String,
    /// The model's label, and the entity it means. A label not listed is dropped.
    pub labels: Vec<(String, String)>,
    /// Labels whose scores are scaled down, by how much.
    pub low_scores: Vec<(String, f64)>,
    /// Its dense layers' arithmetic: `int16`, rounded to 16-bit integers, faster and half the
    /// size; or `f32`, exactly as trained.
    pub precision: ner::Precision,
}

pub struct Policy {
    redact_keys: RegexSet,
    skip_keys: RegexSet,
    pub score_threshold: f64,
    entity_thresholds: Vec<(String, f64)>,
    ignore_entities: Vec<String>,
    key_entities: Vec<String>,
    pub min_length: usize,
    pub models: Vec<Model>,
    /// Templates whose name-model detections are kept; 0 turns templates off.
    pub template_cache: usize,
    /// The gate: how many texts the models must have read a word in, without finding an entity
    /// there, before it is known; 0, the default, turns the gate off. On dev it let one more
    /// medical record number through, and on the load test it saved no reads over templates.
    pub known_after: usize,
    /// The words the gate remembers.
    pub gate_words: usize,
}

fn strings(v: Option<&Value>, what: &str) -> Result<Vec<String>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let Some(items) = v.as_array() else { return Err(format!("{what} must be an array of strings")) };
    let mut out = Vec::new();
    for item in items {
        match item.as_str() {
            Some(s) => out.push(s.to_string()),
            None => return Err(format!("{what} must be an array of strings")),
        }
    }
    Ok(out)
}

fn table<'a>(v: Option<&'a Value>, what: &str) -> Result<&'a [(String, Value)], String> {
    match v {
        None => Ok(&[]),
        Some(Value::Object(members)) => Ok(members.as_slice()),
        Some(_) => Err(format!("{what} must be a table")),
    }
}

fn number(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64().ok_or_else(|| format!("{what} must be a number"))
}

/// Checks that a table has only the keys it may have.
fn known(v: Option<&Value>, what: &str, keys: &[&str]) -> Result<(), String> {
    for (k, _) in table(v, what)? {
        if !keys.contains(&k.as_str()) {
            return Err(format!("{what}: unknown key {k}"));
        }
    }
    Ok(())
}

fn anchored(patterns: &[String], what: &str) -> Result<RegexSet, String> {
    let mut whole = Vec::new();
    for p in patterns {
        Regex::new(p).map_err(|e| format!("{what} pattern {p:?}: {} at {}", e.reason, e.at))?;
        whole.push(format!("^(?:{p})$"));
    }
    let refs: Vec<&str> = whole.iter().map(|s| s.as_str()).collect();
    RegexSet::new(&refs).map_err(|e| format!("{what}: {}", e.reason))
}

impl Policy {
    pub fn parse(text: &str) -> Result<Policy, String> {
        let file = toml::parse(text).map_err(|e| format!("line {}: {}", e.line, e.reason))?;
        let root = Some(&file);
        known(root, "the policy", &["keys", "detect"])?;
        let keys = file.get("keys");
        known(keys, "[keys]", &["redact", "skip"])?;
        let detect = file.get("detect");
        known(detect, "[detect]", &["score_threshold", "min_length", "ignore_entities", "entity_thresholds", "keys", "models", "template_cache", "gate"])?;
        let get = |name: &str| detect.and_then(|d| d.get(name));

        let mut entity_thresholds = Vec::new();
        for (entity, v) in table(get("entity_thresholds"), "[detect.entity_thresholds]")? {
            entity_thresholds.push((entity.clone(), number(v, entity)?));
        }
        known(get("keys"), "[detect.keys]", &["entities"])?;
        known(get("gate"), "[detect.gate]", &["known_after", "words"])?;
        let whole = |v: Option<&Value>, what: &str, default: usize| -> Result<usize, String> {
            match v {
                Some(v) => v.as_u64().map(|n| n as usize).ok_or_else(|| format!("{what} must be a whole number")),
                None => Ok(default),
            }
        };
        let gate = get("gate");
        let mut models = Vec::new();
        if let Some(list) = get("models") {
            let Some(list) = list.as_array() else { return Err("[[detect.models]] must be an array of tables".to_string()) };
            for m in list {
                known(Some(m), "[[detect.models]]", &["name", "path", "labels", "low_scores", "precision"])?;
                let text = |k: &str| m.get(k).and_then(|v| v.as_str()).map(|s| s.to_string()).ok_or_else(|| format!("[[detect.models]] needs {k}"));
                let mut labels = Vec::new();
                for (label, entity) in table(m.get("labels"), "labels")? {
                    let Some(entity) = entity.as_str() else { return Err(format!("labels.{label} must be a string")) };
                    labels.push((label.clone(), entity.to_string()));
                }
                let mut low_scores = Vec::new();
                for (label, factor) in table(m.get("low_scores"), "low_scores")? {
                    low_scores.push((label.clone(), number(factor, label)?));
                }
                let precision = match m.get("precision").map(|v| v.as_str()) {
                    None | Some(Some("int16")) => ner::Precision::Int16,
                    Some(Some("f32")) => ner::Precision::F32,
                    _ => return Err("[[detect.models]] precision must be \"int16\" or \"f32\"".to_string()),
                };
                models.push(Model { name: text("name")?, path: text("path")?, labels, low_scores, precision });
            }
        }
        Ok(Policy {
            redact_keys: anchored(&strings(keys.and_then(|k| k.get("redact")), "keys.redact")?, "keys.redact")?,
            skip_keys: anchored(&strings(keys.and_then(|k| k.get("skip")), "keys.skip")?, "keys.skip")?,
            score_threshold: match get("score_threshold") {
                Some(v) => number(v, "score_threshold")?,
                None => 0.4,
            },
            entity_thresholds,
            ignore_entities: strings(get("ignore_entities"), "ignore_entities")?,
            key_entities: strings(get("keys").and_then(|k| k.get("entities")), "detect.keys.entities")?,
            min_length: match get("min_length") {
                Some(v) => v.as_u64().ok_or("min_length must be a whole number")? as usize,
                None => 0,
            },
            models,
            template_cache: whole(get("template_cache"), "template_cache", 100_000)?,
            known_after: whole(gate.and_then(|g| g.get("known_after")), "gate.known_after", 0)?,
            gate_words: whole(gate.and_then(|g| g.get("words")), "gate.words", 200_000)?,
        })
    }

    /// Whether detections of this entity are dropped whatever their score.
    pub fn ignores(&self, entity: &str) -> bool {
        self.ignore_entities.iter().any(|e| e == entity)
    }

    /// The value under this key is redacted whole, whatever it holds.
    pub fn redacts_key(&self, key: &str) -> bool {
        self.redact_keys.is_full_match_any(key)
    }

    /// The value under this key is left as it is: identity set by the deployment, not the app.
    pub fn skips_key(&self, key: &str) -> bool {
        self.skip_keys.is_full_match_any(key)
    }

    /// Whether a detection of this entity in an attribute key is redacted.
    pub fn accepts_in_key(&self, entity: &str) -> bool {
        self.key_entities.iter().any(|e| e == entity)
    }

    /// Whether a detection of this entity with this score is redacted.
    pub fn accepts(&self, entity: &str, score: f64) -> bool {
        if self.ignore_entities.iter().any(|e| e == entity) {
            return false;
        }
        let mut threshold = self.score_threshold;
        for (e, t) in &self.entity_thresholds {
            if e == entity {
                threshold = *t;
            }
        }
        score >= threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_unknown_settings() {
        assert!(Policy::parse("[keys]\nredact = ['(']").is_err());
        assert!(Policy::parse("[detect]\nlanguage = 'en'").is_err());
        assert!(Policy::parse("[nope]").is_err());
        assert!(Policy::parse("[detect.gate]\nknown_after = -1").is_err());
        assert!(Policy::parse("[detect.gate]\nsize = 1").is_err());
        assert!(Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nprecision = 'int4'").is_err());
        let p = Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nprecision = 'f32'").unwrap();
        assert_eq!(p.models[0].precision, ner::Precision::F32);
    }

    #[test]
    fn speed_settings_have_defaults() {
        let p = Policy::parse("").unwrap();
        assert_eq!((p.template_cache, p.known_after, p.gate_words), (100_000, 0, 200_000));
        let p = Policy::parse("[detect]\ntemplate_cache = 0\n[detect.gate]\nknown_after = 0\nwords = 10").unwrap();
        assert_eq!((p.template_cache, p.known_after, p.gate_words), (0, 0, 10));
    }
}

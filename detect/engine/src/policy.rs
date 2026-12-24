use json::Value;
use regex::{Regex, RegexSet};

use crate::detect::{key_of_field, SLOT_DETECTOR};
use crate::keyed::{key_spellings, keyed_value_hits};
use crate::machine_names::is_part_of_a_name;
use crate::settings_values::{boolean, number, refuse_unknown_keys, share, string_array, table_members, whole_number};
use crate::slot_evidence::SlotSettings;
use crate::types::{self, DefinedType};
use hits::Hit;
use patterns::Recognizers;
use strict::IdShapes;

const DEFAULT_SCORE_THRESHOLD: f64 = 0.4;
const DEFAULT_TEMPLATE_CACHE: usize = 100_000;
const DEFAULT_GATE_WORDS: usize = 200_000;
const DEFAULT_SLOTS: SlotSettings = SlotSettings { enabled: true, min_observations: 8, min_share: 0.5, max_templates: 10_000, half_life: 1_000 };
const DEFAULT_STRICT_ALLOWED_KEYS: &[&str] = &[
    "(k8s|container|cloud|faas|os|telemetry|otel|deployment|service)_.*",
    "host_(name|id|arch|type|image_.*)",
    "process_(pid|parent_pid|runtime_.*|executable_name)",
    "(http_)?(method|request_method|status|status_code|response_status_code|flavor|scheme|route)",
    "url_scheme",
    "network_(protocol_.*|transport|type)",
    "net_(transport|protocol_.*)",
    "server_port",
    "rpc_(system|service|method|grpc_status_code)",
    "db_(system|operation|operation_name|name|namespace)",
    "messaging_(system|operation|destination_name)",
    "thread_(id|name)",
    "(log_)?level",
    "severity(_text)?",
    "(duration|latency|elapsed|took|timeout)(_(ms|us|ns|s|seconds|millis))?",
    "bytes|size|count|attempts|retries|port|pid|line|qty|quantity|amount|currency|region|env|environment|version|build|caller|state|outcome|result|op|action|event|component|module|logger|kind|span_kind|error_type|exception_type",
    "(trace|span|parent_span|request|correlation)_id",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub name: String,
    pub path: String,
    pub labels: Vec<(String, String)>,
    pub low_scores: Vec<(String, f64)>,
    pub find_above: Option<ner::LeastProbabilities>,
    pub precision: ner::Precision,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DetectionMode {
    Standard,
    Strict,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub known_after: usize,
    pub words: usize,
}

pub struct Policy {
    pub recognizers: Recognizers,
    whole_value_keys: Vec<(String, RegexSet)>,
    redact_keys: RegexSet,
    skip_keys: RegexSet,
    machine_name_keys: RegexSet,
    pub score_threshold: f64,
    entity_thresholds: Vec<(String, f64)>,
    ignore_entities: Vec<String>,
    key_entities: Vec<String>,
    keyed_values: Vec<(String, RegexSet)>,
    pub min_length: usize,
    pub models: Vec<Model>,
    pub template_cache: usize,
    pub gate: Gate,
    pub mode: DetectionMode,
    pub slots: SlotSettings,
    strict_allowed_keys: RegexSet,
    pub strict_shapes: IdShapes,
}

fn full_match_set(patterns: &[String], setting: &str) -> Result<RegexSet, String> {
    let mut anchored = Vec::with_capacity(patterns.len());
    for pattern in patterns {
        Regex::new(pattern).map_err(|error| format!("{setting} pattern {pattern:?}: {} at {}", error.reason, error.at))?;
        anchored.push(format!("^(?:{pattern})$"));
    }
    let anchored: Vec<&str> = anchored.iter().map(String::as_str).collect();
    RegexSet::new(&anchored).map_err(|error| format!("{setting}: {}", error.reason))
}

fn key_set(keys: Option<&Value>, name: &str) -> Result<RegexSet, String> {
    let setting = format!("keys.{name}");
    full_match_set(&string_array(keys.and_then(|keys| keys.get(name)), &setting)?, &setting)
}

pub fn key_name_set(patterns: &[String], setting: &str) -> Result<RegexSet, String> {
    let with_any_prefix: Vec<String> = patterns.iter().map(|pattern| format!("(?:.*_)?(?:{pattern})")).collect();
    full_match_set(&with_any_prefix, setting)
}

fn parse_keyed_values(table: Option<&Value>) -> Result<Vec<(String, RegexSet)>, String> {
    let mut keyed_values = Vec::new();
    for (entity, keys) in table_members(table, "[detect.keyed_values]")? {
        let setting = format!("detect.keyed_values.{entity}");
        keyed_values.push((entity.clone(), key_name_set(&string_array(Some(keys), &setting)?, &setting)?));
    }
    Ok(keyed_values)
}

fn parse_mode(value: Option<&Value>) -> Result<DetectionMode, String> {
    match value.map(Value::as_str) {
        None | Some(Some("standard")) => Ok(DetectionMode::Standard),
        Some(Some("strict")) => Ok(DetectionMode::Strict),
        _ => Err("[detect] mode must be \"standard\" or \"strict\"".to_string()),
    }
}

fn parse_slots(table: Option<&Value>) -> Result<SlotSettings, String> {
    refuse_unknown_keys(table, "[detect.slots]", &["enabled", "min_observations", "min_share", "max_templates", "half_life"])?;
    let setting = |name: &str| table.and_then(|table| table.get(name));
    let half_life = whole_number(setting("half_life"), "slots.half_life", DEFAULT_SLOTS.half_life)?;
    if half_life == 0 {
        return Err("slots.half_life must be at least 1".to_string());
    }
    Ok(SlotSettings {
        enabled: boolean(setting("enabled"), "slots.enabled", DEFAULT_SLOTS.enabled)?,
        min_observations: whole_number(setting("min_observations"), "slots.min_observations", DEFAULT_SLOTS.min_observations)?.max(1),
        min_share: share(setting("min_share"), "slots.min_share", DEFAULT_SLOTS.min_share)?,
        max_templates: whole_number(setting("max_templates"), "slots.max_templates", DEFAULT_SLOTS.max_templates)?,
        half_life,
    })
}

fn parse_strict(table: Option<&Value>) -> Result<(RegexSet, IdShapes), String> {
    refuse_unknown_keys(table, "[detect.strict]", &["allow_keys", "allow_uuids", "allow_hex_ids"])?;
    let setting = |name: &str| table.and_then(|table| table.get(name));
    let allowed_keys = match setting("allow_keys") {
        Some(keys) => string_array(Some(keys), "strict.allow_keys")?,
        None => DEFAULT_STRICT_ALLOWED_KEYS.iter().map(|pattern| pattern.to_string()).collect(),
    };
    let shapes = IdShapes {
        allow_uuids: boolean(setting("allow_uuids"), "strict.allow_uuids", true)?,
        allow_hex_ids: boolean(setting("allow_hex_ids"), "strict.allow_hex_ids", true)?,
    };
    Ok((full_match_set(&allowed_keys, "strict.allow_keys")?, shapes))
}

fn probability(value: &Value, setting: &str) -> Result<f32, String> {
    let least = number(value, setting)?;
    if least > 0.0 && least <= 1.0 {
        Ok(least as f32)
    } else {
        Err(format!("[[detect.models]] {setting} must be above 0 and at most 1"))
    }
}

fn parse_least_probabilities(model: &Value) -> Result<Option<ner::LeastProbabilities>, String> {
    let mut by_label = Vec::new();
    for (label, least) in table_members(model.get("find_label_above"), "find_label_above")? {
        by_label.push((label.clone(), probability(least, &format!("find_label_above.{label}"))?));
    }
    match model.get("find_above") {
        Some(least) => Ok(Some(ner::LeastProbabilities { by_default: probability(least, "find_above")?, by_label })),
        None if by_label.is_empty() => Ok(None),
        None => Err("[[detect.models]] find_label_above needs find_above".to_string()),
    }
}

fn parse_model(model: &Value) -> Result<Model, String> {
    refuse_unknown_keys(Some(model), "[[detect.models]]", &["name", "path", "labels", "low_scores", "find_above", "find_label_above", "precision"])?;
    let required_string = |key: &str| model.get(key).and_then(Value::as_str).map(str::to_string).ok_or_else(|| format!("[[detect.models]] needs {key}"));
    let mut labels = Vec::new();
    for (label, entity) in table_members(model.get("labels"), "labels")? {
        let entity = entity.as_str().ok_or_else(|| format!("labels.{label} must be a string"))?;
        labels.push((label.clone(), entity.to_string()));
    }
    let mut low_scores = Vec::new();
    for (label, factor) in table_members(model.get("low_scores"), "low_scores")? {
        low_scores.push((label.clone(), number(factor, label)?));
    }
    let find_above = parse_least_probabilities(model)?;
    let precision = match model.get("precision").map(Value::as_str) {
        None | Some(Some("int16")) => ner::Precision::Int16,
        Some(Some("f32")) => ner::Precision::F32,
        _ => return Err("[[detect.models]] precision must be \"int16\" or \"f32\"".to_string()),
    };
    Ok(Model { name: required_string("name")?, path: required_string("path")?, labels, low_scores, find_above, precision })
}

fn parse_models(models: Option<&Value>) -> Result<Vec<Model>, String> {
    let Some(models) = models else { return Ok(Vec::new()) };
    let models = models.as_array().ok_or("[[detect.models]] must be an array of tables")?;
    models.iter().map(parse_model).collect()
}

fn entity_named_by_spellings<'a>(keys_by_entity: &'a [(String, RegexSet)], spellings: &[String]) -> Option<&'a str> {
    spellings.iter().find_map(|spelling| keys_by_entity.iter().find(|(_, keys)| keys.is_full_match_any(spelling)).map(|(entity, _)| entity.as_str()))
}

impl Policy {
    pub fn parse(text: &str) -> Result<Policy, String> {
        Policy::parse_with_files(text, &|path| Err(format!("{path}: no files can be read here")))
    }

    pub fn parse_with_files(text: &str, read_file: &dyn Fn(&str) -> Result<String, String>) -> Result<Policy, String> {
        let file = toml::parse(text).map_err(|error| format!("line {}: {}", error.line, error.reason))?;
        refuse_unknown_keys(Some(&file), "the policy", &["keys", "detect", "owners", "prompts"])?;
        let keys = file.get("keys");
        refuse_unknown_keys(keys, "[keys]", &["redact", "skip", "machine_names"])?;
        let detect = file.get("detect");
        refuse_unknown_keys(
            detect,
            "[detect]",
            &["mode", "score_threshold", "min_length", "ignore_entities", "entity_thresholds", "keys", "keyed_values", "models", "template_cache", "gate", "slots", "strict", "types"],
        )?;
        let setting = |name: &str| detect.and_then(|detect| detect.get(name));
        refuse_unknown_keys(setting("keys"), "[detect.keys]", &["entities"])?;
        let gate = setting("gate");
        refuse_unknown_keys(gate, "[detect.gate]", &["known_after", "words"])?;
        let gate_setting = |name: &str| gate.and_then(|gate| gate.get(name));

        let (strict_allowed_keys, strict_shapes) = parse_strict(setting("strict"))?;
        let mut entity_thresholds = Vec::new();
        for (entity, threshold) in table_members(setting("entity_thresholds"), "[detect.entity_thresholds]")? {
            entity_thresholds.push((entity.clone(), number(threshold, entity)?));
        }
        let models = parse_models(setting("models"))?;
        let model_entities: Vec<&str> = models.iter().flat_map(|model| model.labels.iter().map(|(_, entity)| entity.as_str())).collect();
        let defined_types = types::parse_types(setting("types"), read_file)?;
        let mut ignore_entities = string_array(setting("ignore_entities"), "ignore_entities")?;
        ignore_entities.extend(defined_types.iter().filter(|defined| !defined.enabled).map(|defined| defined.definition.entity.clone()));
        let is_ignored = |entity: &str| ignore_entities.iter().any(|ignored| ignored == entity);
        let recognizers = types::recognizers_with(&defined_types, &model_entities, &is_ignored)?;
        let mut whole_value_keys = Vec::new();
        for defined in defined_types.iter().filter(|defined| !defined.keys.is_empty() && !is_ignored(&defined.definition.entity)) {
            let entity = &defined.definition.entity;
            whole_value_keys.push((entity.clone(), key_name_set(&defined.keys, &format!("detect.types {entity}: keys"))?));
        }
        let policy = Policy {
            recognizers,
            whole_value_keys,
            redact_keys: key_set(keys, "redact")?,
            skip_keys: key_set(keys, "skip")?,
            machine_name_keys: key_set(keys, "machine_names")?,
            score_threshold: match setting("score_threshold") {
                Some(threshold) => number(threshold, "score_threshold")?,
                None => DEFAULT_SCORE_THRESHOLD,
            },
            entity_thresholds,
            ignore_entities,
            key_entities: string_array(setting("keys").and_then(|keys| keys.get("entities")), "detect.keys.entities")?,
            keyed_values: parse_keyed_values(setting("keyed_values"))?,
            min_length: whole_number(setting("min_length"), "min_length", 0)?,
            models,
            template_cache: whole_number(setting("template_cache"), "template_cache", DEFAULT_TEMPLATE_CACHE)?,
            gate: Gate {
                known_after: whole_number(gate_setting("known_after"), "gate.known_after", 0)?,
                words: whole_number(gate_setting("words"), "gate.words", DEFAULT_GATE_WORDS)?,
            },
            mode: parse_mode(setting("mode"))?,
            slots: parse_slots(setting("slots"))?,
            strict_allowed_keys,
            strict_shapes,
        };
        for defined in defined_types.iter().filter(|defined| !policy.ignores(&defined.definition.entity)) {
            policy.check_examples(defined)?;
        }
        Ok(policy)
    }

    fn check_examples(&self, defined: &DefinedType) -> Result<(), String> {
        let entity = defined.definition.entity.as_str();
        for example in &defined.must_match {
            if example.len() < self.min_length {
                return Err(format!("detect.types {entity}: must_match {example:?} is shorter than min_length, so it's never scanned"));
            }
            if !self.finds(entity, example) {
                return Err(format!("detect.types {entity}: must_match {example:?} isn't found with a score that counts"));
            }
        }
        match defined.must_not_match.iter().find(|example| self.finds(entity, example)) {
            Some(example) => Err(format!("detect.types {entity}: must_not_match {example:?} is found")),
            None => Ok(()),
        }
    }

    fn finds(&self, entity: &str, text: &str) -> bool {
        let is_found = |found: &str, score: f64| found == entity && self.accepts(found, score);
        self.recognizers.scan(text).iter().any(|hit| is_found(hit.entity, hit.score))
            || keyed_value_hits(text, &patterns::keyed_values(text), self).iter().any(|hit| is_found(&hit.entity, hit.score))
    }

    pub fn ignores(&self, entity: &str) -> bool {
        self.ignore_entities.iter().any(|ignored| ignored == entity)
    }

    pub fn redacts_key(&self, key: &str) -> bool {
        self.redact_keys.is_full_match_any(key) || self.entity_of_whole_value(key).is_some()
    }

    pub fn entity_of_whole_value(&self, key: &str) -> Option<&str> {
        if self.whole_value_keys.is_empty() {
            return None;
        }
        entity_named_by_spellings(&self.whole_value_keys, &key_spellings(key))
    }

    pub fn skips_key(&self, key: &str) -> bool {
        self.skip_keys.is_full_match_any(key)
    }

    fn holds_machine_names(&self, field: &str) -> bool {
        self.machine_name_keys.is_full_match_any(key_of_field(field).unwrap_or(field))
    }

    pub fn hits_that_count_in(&self, field: &str, text: &str, hits: &[Hit]) -> Vec<Hit> {
        if hits.is_empty() || !self.holds_machine_names(field) {
            return hits.to_vec();
        }
        let is_guess = |hit: &Hit| hit.detector == SLOT_DETECTOR || self.models.iter().any(|model| model.name == hit.detector);
        hits.iter().filter(|hit| !(is_guess(hit) && is_part_of_a_name(text, hit))).cloned().collect()
    }

    pub fn accepts_in_key(&self, entity: &str) -> bool {
        self.key_entities.iter().any(|accepted| accepted == entity)
    }

    pub fn keyed_value_entity(&self, key: &str) -> Option<&str> {
        if self.whole_value_keys.is_empty() && self.keyed_values.is_empty() {
            return None;
        }
        let spellings = key_spellings(key);
        entity_named_by_spellings(&self.whole_value_keys, &spellings).or_else(|| entity_named_by_spellings(&self.keyed_values, &spellings))
    }

    pub fn is_strict(&self) -> bool {
        self.mode == DetectionMode::Strict
    }

    pub fn strict_allows_key(&self, key: &str) -> bool {
        key_spellings(key).iter().any(|spelling| self.strict_allowed_keys.is_full_match_any(spelling))
    }

    pub fn accepts(&self, entity: &str, score: f64) -> bool {
        if self.ignores(entity) {
            return false;
        }
        let threshold = self.entity_thresholds.iter().rev().find(|(named, _)| named == entity).map_or(self.score_threshold, |(_, threshold)| *threshold);
        score >= threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_unknown_or_malformed_settings() {
        assert!(Policy::parse("[keys]\nredact = ['(']").is_err());
        assert!(Policy::parse("[detect]\nlanguage = 'en'").is_err());
        assert!(Policy::parse("[nope]").is_err());
        assert!(Policy::parse("[detect.gate]\nknown_after = -1").is_err());
        assert!(Policy::parse("[detect.gate]\nsize = 1").is_err());
        assert!(Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nprecision = 'int4'").is_err());
        let policy = Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nprecision = 'f32'").unwrap();
        assert_eq!(policy.models[0].precision, ner::Precision::F32);
        assert_eq!(policy.models[0].find_above, None);
        assert!(Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nfind_above = 0").is_err());
        let policy = Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nfind_above = 0.2\nfind_label_above = { SECRET = 0.6 }").unwrap();
        assert_eq!(policy.models[0].find_above, Some(ner::LeastProbabilities { by_default: 0.2, by_label: vec![("SECRET".to_string(), 0.6)] }));
        assert!(Policy::parse("[[detect.models]]\nname = 'a'\npath = 'b'\nfind_label_above = { PER = 0.6 }").is_err());
    }

    #[test]
    fn names_the_entity_of_a_value_by_its_key_in_any_spelling() {
        let policy = Policy::parse("[detect.keyed_values]\nMEDICAL_RECORD_NUMBER = ['mrn', 'patient_id']\nPERSON = ['first_name', 'first']").unwrap();
        for key in ["mrn", "MRN", "patient_mrn", "patient.id", "patientId", "PATIENT-ID"] {
            assert_eq!(policy.keyed_value_entity(key), Some("MEDICAL_RECORD_NUMBER"), "{key}");
        }
        for key in ["firstName", "patient.first", "first_name"] {
            assert_eq!(policy.keyed_value_entity(key), Some("PERSON"), "{key}");
        }
        for key in ["mrnx", "id", "patient", "firsts"] {
            assert_eq!(policy.keyed_value_entity(key), None, "{key}");
        }
    }

    #[test]
    fn slots_and_strict_mode_have_defaults_and_refuse_bad_values() {
        let policy = Policy::parse("").unwrap();
        assert_eq!(policy.mode, DetectionMode::Standard);
        assert_eq!(policy.slots, DEFAULT_SLOTS);
        assert!(policy.strict_allows_key("http.method") && policy.strict_allows_key("k8s.pod.name") && policy.strict_allows_key("duration_ms"));
        assert!(!policy.strict_allows_key("user.name") && !policy.strict_allows_key("patient.id") && !policy.strict_allows_key("url.full"));
        let policy = Policy::parse("[detect]\nmode = 'strict'\n[detect.slots]\nenabled = false\nmin_share = 0.7\n[detect.strict]\nallow_keys = ['tenant']\nallow_uuids = false").unwrap();
        assert!(policy.is_strict() && !policy.slots.enabled && policy.slots.min_share == 0.7);
        assert!(policy.strict_allows_key("tenant") && !policy.strict_allows_key("http.method") && !policy.strict_shapes.allow_uuids);
        for broken in ["[detect]\nmode = 'loose'", "[detect.slots]\nmin_share = 2", "[detect.slots]\nhalf_life = 0", "[detect.slots]\nenabled = 1", "[detect.strict]\nallow = []"] {
            assert!(Policy::parse(broken).is_err(), "{broken}");
        }
    }

    #[test]
    fn speed_settings_have_defaults() {
        let policy = Policy::parse("").unwrap();
        assert_eq!((policy.template_cache, policy.gate), (100_000, Gate { known_after: 0, words: 200_000 }));
        let policy = Policy::parse("[detect]\ntemplate_cache = 0\n[detect.gate]\nknown_after = 0\nwords = 10").unwrap();
        assert_eq!((policy.template_cache, policy.gate), (0, Gate { known_after: 0, words: 10 }));
    }
}

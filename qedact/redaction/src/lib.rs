use std::collections::{BTreeMap, HashMap, HashSet};

use engine::{Detector, Hit, Policy, Stats, REDACTED};
use json::Value;
use otlp::{Context, KeyRule, Signal, Visitor};

const SENSITIVE_KEY_ENTITY: &str = "SENSITIVE_KEY";
const SENSITIVE_KEY_DETECTOR: &str = "policy.keys.redact";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Redact,
    Flag,
}

pub fn split_embedded_json(text: &str) -> Option<(&str, Value)> {
    let start = text.find(['{', '['])?;
    let value = json::parse(&text[start..]).ok()?;
    Some((&text[..start], value))
}

fn key_rule(policy: &Policy, key: &str) -> KeyRule {
    if policy.redacts_key(key) {
        KeyRule::Redact
    } else if policy.skips_key(key) {
        KeyRule::Skip
    } else {
        KeyRule::Scan
    }
}

struct TextCollector<'a> {
    policy: &'a Policy,
    seen: HashSet<String>,
    texts: Vec<String>,
}

impl<'a> TextCollector<'a> {
    fn add(&mut self, text: &str) {
        if !text.is_empty() && !self.seen.contains(text) {
            self.seen.insert(text.to_string());
            self.texts.push(text.to_string());
        }
    }

    fn add_json_strings(&mut self, value: &Value) {
        match value {
            Value::String(text) => self.add(text),
            Value::Array(items) => {
                for item in items {
                    self.add_json_strings(item);
                }
            }
            Value::Object(members) => {
                for (key, member) in members {
                    if !self.policy.redacts_key(key) {
                        self.add_json_strings(member);
                    }
                }
            }
            _ => {}
        }
    }
}

impl<'a> Visitor for TextCollector<'a> {
    fn key_rule(&self, key: &str) -> KeyRule {
        key_rule(self.policy, key)
    }

    fn visit_text(&mut self, context: &Context, _: &str, text: &str) -> Option<String> {
        self.add(&context.code_location);
        match split_embedded_json(text) {
            Some((prefix, value)) => {
                self.add(prefix);
                self.add_json_strings(&value);
            }
            None => self.add(text),
        }
        None
    }

    fn visit_key(&mut self, context: &Context, _: &str, key: &str) -> Option<String> {
        self.add(&context.code_location);
        self.add(key);
        None
    }

    fn redaction(&mut self, context: &Context, _: &str) -> Option<String> {
        self.add(&context.code_location);
        None
    }
}

pub fn collect_texts(policy: &Policy, signal: Signal, body: &[u8]) -> Result<Vec<String>, otlp::Error> {
    let mut collector = TextCollector { policy, seen: HashSet::new(), texts: Vec::new() };
    otlp::rewrite(signal, body, &mut collector)?;
    Ok(collector.texts)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FindingKey {
    pub signal: &'static str,
    pub service: String,
    pub instance: String,
    pub field: String,
    pub redacted_code_location: String,
    pub entity: String,
    pub detector: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub count: u64,
    pub highest_score: f64,
    pub first_trace_id: String,
    pub first_span_id: String,
}

pub type Findings = BTreeMap<FindingKey, Finding>;

pub struct Redactor<'a> {
    policy: &'a Policy,
    hits_by_text: HashMap<String, Vec<Hit>>,
    mode: Mode,
    findings: Findings,
}

impl<'a> Redactor<'a> {
    pub fn into_findings(self) -> Findings {
        self.findings
    }

    pub fn new(policy: &'a Policy, texts: Vec<String>, hits: Vec<Vec<Hit>>, mode: Mode) -> Redactor<'a> {
        Redactor { policy, hits_by_text: texts.into_iter().zip(hits).collect(), mode, findings: BTreeMap::new() }
    }

    fn redacts(&self) -> bool {
        self.mode == Mode::Redact
    }

    fn record(&mut self, context: &Context, field: &str, entity: &str, detector: &str, count: u64, score: f64) {
        let key = FindingKey {
            signal: context.signal.name(),
            service: context.service.clone(),
            instance: context.instance.clone(),
            field: field.to_string(),
            redacted_code_location: self.redacted_even_when_flagging(&context.code_location),
            entity: entity.to_string(),
            detector: detector.to_string(),
        };
        let finding = self.findings.entry(key).or_insert_with(|| Finding {
            count: 0,
            highest_score: 0.0,
            first_trace_id: context.trace_id.clone(),
            first_span_id: context.span_id.clone(),
        });
        finding.count += count;
        finding.highest_score = finding.highest_score.max(score);
    }

    fn record_sensitive_key(&mut self, context: &Context, field: &str) {
        self.record(context, field, SENSITIVE_KEY_ENTITY, SENSITIVE_KEY_DETECTOR, 1, 1.0);
    }

    fn redacted_even_when_flagging(&self, text: &str) -> String {
        match self.hits_by_text.get(text) {
            Some(hits) if !hits.is_empty() => engine::redact(text, hits),
            _ => text.to_string(),
        }
    }

    fn apply_hits(&mut self, text: &str, field: &str, context: &Context, in_key: bool) -> Option<String> {
        let found = self.hits_by_text.get(text)?;
        let hits: Vec<Hit> = found.iter().filter(|hit| !in_key || self.policy.accepts_in_key(&hit.entity)).cloned().collect();
        if hits.is_empty() {
            return None;
        }
        let mut tally: BTreeMap<(String, String), (u64, f64)> = BTreeMap::new();
        for hit in &hits {
            let (count, highest_score) = tally.entry((hit.entity.clone(), hit.detector.clone())).or_insert((0, 0.0));
            *count += 1;
            *highest_score = highest_score.max(hit.score);
        }
        for ((entity, detector), (count, highest_score)) in tally {
            self.record(context, field, &entity, &detector, count, highest_score);
        }
        if self.redacts() {
            Some(engine::redact(text, &hits))
        } else {
            None
        }
    }

    fn apply_to_json(&mut self, value: &mut Value, field: &str, context: &Context) -> bool {
        match value {
            Value::String(text) => match self.apply_hits(text, field, context, false) {
                Some(redacted) => {
                    *text = redacted;
                    true
                }
                None => false,
            },
            Value::Array(items) => {
                let item_field = format!("{field}[]");
                let mut changed = false;
                for item in items.iter_mut() {
                    changed |= self.apply_to_json(item, &item_field, context);
                }
                changed
            }
            Value::Object(members) => {
                let mut changed = false;
                for (key, member) in members.iter_mut() {
                    let member_field = format!("{field}[{key}]");
                    if !self.policy.redacts_key(key) {
                        changed |= self.apply_to_json(member, &member_field, context);
                    } else if !is_already_empty(member) {
                        self.record_sensitive_key(context, &member_field);
                        if self.redacts() {
                            *member = Value::String(REDACTED.to_string());
                            changed = true;
                        }
                    }
                }
                changed
            }
            _ => false,
        }
    }
}

fn is_already_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty() || text == REDACTED,
        _ => false,
    }
}

impl<'a> Visitor for Redactor<'a> {
    fn key_rule(&self, key: &str) -> KeyRule {
        key_rule(self.policy, key)
    }

    fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String> {
        let Some((prefix, mut value)) = split_embedded_json(text) else {
            return self.apply_hits(text, field, context, false);
        };
        let redacted_prefix = self.apply_hits(prefix, field, context, false);
        let json_changed = self.apply_to_json(&mut value, &format!("{field}.json"), context);
        if redacted_prefix.is_none() && !json_changed {
            return None;
        }
        let mut rewritten = redacted_prefix.unwrap_or_else(|| prefix.to_string());
        json::write(&mut rewritten, &value);
        Some(rewritten)
    }

    fn visit_key(&mut self, context: &Context, field: &str, key: &str) -> Option<String> {
        self.apply_hits(key, field, context, true)
    }

    fn redaction(&mut self, context: &Context, field: &str) -> Option<String> {
        self.record_sensitive_key(context, field);
        if self.redacts() {
            Some(REDACTED.to_string())
        } else {
            None
        }
    }
}

pub struct Redaction {
    pub body: Vec<u8>,
    pub findings: Findings,
    pub stats: Stats,
}

#[derive(Debug)]
pub enum RedactionError {
    NotOtlp(otlp::Error),
    SecondWalkFailed,
}

pub fn redact_request(policy: &Policy, detector: &Detector, signal: Signal, body: &[u8], mode: Mode) -> Result<Redaction, RedactionError> {
    let texts = collect_texts(policy, signal, body).map_err(RedactionError::NotOtlp)?;
    let (hits, stats) = detector.analyze(&texts, policy);
    let mut redactor = Redactor::new(policy, texts, hits, mode);
    let redacted = otlp::rewrite(signal, body, &mut redactor).map_err(|_| RedactionError::SecondWalkFailed)?;
    Ok(Redaction { body: redacted, findings: redactor.into_findings(), stats })
}

#[cfg(test)]
mod tests {
    use super::split_embedded_json;

    #[test]
    fn splits_json_from_the_text_before_it() {
        assert!(split_embedded_json("no json here").is_none());
        assert!(split_embedded_json("broken {json").is_none());
        let (prefix, value) = split_embedded_json("x [1, \"a\"]").unwrap();
        assert_eq!(prefix, "x ");
        assert_eq!(value.as_array().map(|items| items.len()), Some(2));
    }
}

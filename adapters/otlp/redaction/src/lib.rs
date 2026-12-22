use std::collections::{BTreeMap, HashMap, HashSet};

pub use engine::TextOrigin;

use engine::{Detector, Hit, Policy, Stats, REDACTED};
use findings::{FindingKey, Findings, Mode, Trace};
use json::Value;
use otlp::{Context, KeyRule, Signal, Visitor};

const SENSITIVE_KEY_ENTITY: &str = "SENSITIVE_KEY";
const SENSITIVE_KEY_DETECTOR: &str = "policy.keys.redact";

pub fn split_embedded_json(text: &str) -> Option<(&str, Value)> {
    let start = text.find(['{', '['])?;
    let value = json::parse(&text[start..]).ok()?;
    Some((&text[..start], value))
}

fn label_of_key(policy: &Policy, key: Option<&str>) -> String {
    key.and_then(|key| policy.entity_of_whole_value(key)).map_or_else(|| REDACTED.to_string(), |entity| format!("<{entity}>"))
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

const CODE_LOCATION_FIELD: &str = "code.location";

struct TextCollector<'a> {
    policy: &'a Policy,
    seen: HashSet<String>,
    texts: Vec<String>,
    origins: Option<Vec<TextOrigin>>,
}

impl<'a> TextCollector<'a> {
    fn new(policy: &'a Policy, records_origins: bool) -> TextCollector<'a> {
        TextCollector { policy, seen: HashSet::new(), texts: Vec::new(), origins: records_origins.then(Vec::new) }
    }

    fn add(&mut self, context: &Context, field: &str, text: &str) {
        if !text.is_empty() && !self.seen.contains(text) {
            self.seen.insert(text.to_string());
            self.texts.push(text.to_string());
            if let Some(origins) = self.origins.as_mut() {
                origins.push(TextOrigin { service: context.service.clone(), field: field.to_string() });
            }
        }
    }

    fn add_code_location(&mut self, context: &Context) {
        self.add(context, CODE_LOCATION_FIELD, &context.code_location);
    }

    fn add_json_strings(&mut self, context: &Context, field: &str, value: &Value) {
        match value {
            Value::String(text) => self.add(context, field, text),
            Value::Array(items) => {
                for item in items {
                    self.add_json_strings(context, field, item);
                }
            }
            Value::Object(members) => {
                for (key, member) in members {
                    if !self.policy.redacts_key(key) {
                        self.add_json_strings(context, field, member);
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

    fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String> {
        self.add_code_location(context);
        match split_embedded_json(text) {
            Some((prefix, value)) => {
                self.add(context, field, prefix);
                self.add_json_strings(context, field, &value);
            }
            None => self.add(context, field, text),
        }
        None
    }

    fn visit_key(&mut self, context: &Context, field: &str, key: &str) -> Option<String> {
        self.add_code_location(context);
        self.add(context, field, key);
        None
    }

    fn redaction(&mut self, context: &Context, _: &str) -> Option<String> {
        self.add_code_location(context);
        None
    }
}

pub fn collect_texts(policy: &Policy, signal: Signal, body: &[u8]) -> Result<Vec<String>, otlp::Error> {
    let mut collector = TextCollector::new(policy, false);
    otlp::rewrite(signal, body, &mut collector)?;
    Ok(collector.texts)
}

pub fn collect_texts_with_origins(policy: &Policy, signal: Signal, body: &[u8]) -> Result<Vec<(String, TextOrigin)>, otlp::Error> {
    let mut collector = TextCollector::new(policy, true);
    otlp::rewrite(signal, body, &mut collector)?;
    Ok(collector.texts.into_iter().zip(collector.origins.unwrap_or_default()).collect())
}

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
        self.mode.redacts()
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
            action: self.mode.action(),
        };
        findings::add(&mut self.findings, key, &Trace { trace_id: &context.trace_id, span_id: &context.span_id }, count, score);
    }

    fn record_sensitive_key(&mut self, context: &Context, field: &str) {
        let defined_entity = engine::key_of_field(field).and_then(|key| self.policy.entity_of_whole_value(key));
        let (entity, detector) = defined_entity.map_or((SENSITIVE_KEY_ENTITY, SENSITIVE_KEY_DETECTOR), |entity| (entity, engine::POLICY_RECOGNIZER));
        self.record(context, field, entity, detector, 1, 1.0);
    }

    fn redacted_even_when_flagging(&self, text: &str) -> String {
        match self.hits_by_text.get(text) {
            Some(hits) => engine::redact(text, &self.policy.hits_that_count_in(CODE_LOCATION_FIELD, text, hits)),
            None => text.to_string(),
        }
    }

    fn apply_hits(&mut self, text: &str, field: &str, context: &Context, in_key: bool) -> Option<String> {
        let found = self.hits_by_text.get(text)?;
        let mut hits = self.policy.hits_that_count_in(field, text, found);
        hits.retain(|hit| !in_key || self.policy.accepts_in_key(&hit.entity));
        if hits.is_empty() {
            return None;
        }
        for tally in findings::tally(&hits) {
            self.record(context, field, &tally.entity, &tally.detector, tally.count, tally.highest_score);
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
                        continue;
                    }
                    let label = label_of_key(self.policy, Some(key));
                    if !is_already_empty(member, &label) {
                        self.record_sensitive_key(context, &member_field);
                        if self.redacts() {
                            *member = Value::String(label);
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

fn is_already_empty(value: &Value, label: &str) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty() || text == label,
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
            Some(label_of_key(self.policy, engine::key_of_field(field)))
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
    let collected = collect_texts_with_origins(policy, signal, body).map_err(RedactionError::NotOtlp)?;
    let (texts, origins): (Vec<String>, Vec<TextOrigin>) = collected.into_iter().unzip();
    let (hits, stats) = detector.analyze_from(&texts, &origins, policy);
    let mut redactor = Redactor::new(policy, texts, hits, mode);
    let redacted = otlp::rewrite(signal, body, &mut redactor).map_err(|_| RedactionError::SecondWalkFailed)?;
    Ok(Redaction { body: redacted, findings: redactor.into_findings(), stats })
}

#[cfg(test)]
mod tests {
    use super::{collect_texts, collect_texts_with_origins, split_embedded_json, Policy, Signal, TextOrigin};
    use otlp::build::{logs_request, Attributes, LogRecord, Resource, Scope};

    #[test]
    fn splits_json_from_the_text_before_it() {
        assert!(split_embedded_json("no json here").is_none());
        assert!(split_embedded_json("broken {json").is_none());
        let (prefix, value) = split_embedded_json("x [1, \"a\"]").unwrap();
        assert_eq!(prefix, "x ");
        assert_eq!(value.as_array().map(|items| items.len()), Some(2));
    }

    #[test]
    fn says_which_service_and_field_each_text_came_from() {
        let policy = Policy::parse("[keys]\nredact = [\"patient.ssn\"]\n").unwrap();
        let mut resource = Resource::new();
        resource.string_attribute("service.name", "labs");
        let mut record = LogRecord::new(1);
        record
            .body(r#"loaded {"name":"Ada Okafor","ssn":"x"}"#)
            .string_attribute("patient.note", "call Ada")
            .string_attribute("patient.ssn", "536-22-8814")
            .string_attribute("code.file.path", "labs/notify.py");
        let request = logs_request(&resource, &Scope::unnamed(), &[record]);
        let origin = |field: &str| TextOrigin { service: "labs".to_string(), field: field.to_string() };
        let collected = collect_texts_with_origins(&policy, Signal::Logs, &request).unwrap();
        assert!(collected.contains(&("Ada Okafor".to_string(), origin("log.body"))), "{collected:?}");
        assert!(collected.contains(&("call Ada".to_string(), origin("log.attributes[patient.note]"))), "{collected:?}");
        assert!(collected.contains(&("labs/notify.py".to_string(), origin("code.location"))), "{collected:?}");
        assert!(!collected.iter().any(|(text, _)| text == "536-22-8814"));
        let texts: Vec<String> = collected.into_iter().map(|(text, _)| text).collect();
        assert_eq!(texts, collect_texts(&policy, Signal::Logs, &request).unwrap());
    }

    #[test]
    fn hides_identifiers_in_names_and_other_identifier_fields() {
        use super::{Hit, Mode, Redactor};
        let policy = Policy::parse("[detect.keys]\nentities = [\"EMAIL_ADDRESS\"]\n").unwrap();
        let email = "ada@clinic.org";
        let mut record = otlp::Message::new();
        record.string(3, email);
        let mut scope = otlp::Message::new();
        scope.string(1, email).string(2, email);
        let mut scope_logs = otlp::Message::new();
        scope_logs.message(1, &scope).message(2, &record).string(3, email);
        let mut resource_logs = otlp::Message::new();
        resource_logs.message(2, &scope_logs).string(3, email);
        let mut request = otlp::Message::new();
        request.message(1, &resource_logs);
        let request = request.into_bytes();
        let texts = collect_texts(&policy, Signal::Logs, &request).unwrap();
        assert_eq!(texts, vec![email.to_string()]);
        let hit = Hit { start: 0, end: email.len(), entity: "EMAIL_ADDRESS".to_string(), detector: "test".to_string(), score: 1.0 };
        let mut redactor = Redactor::new(&policy, texts, vec![vec![hit]], Mode::Redact);
        let rewritten = otlp::rewrite(Signal::Logs, &request, &mut redactor).unwrap();
        assert!(!String::from_utf8_lossy(&rewritten).contains("clinic"));
        assert_eq!(redactor.into_findings().values().map(|finding| finding.count).sum::<u64>(), 5);
    }

    #[test]
    fn a_defined_type_names_every_value_under_its_keys_whatever_it_holds() {
        use super::{Detector, Mode};
        let policy = Policy::parse("[[detect.types]]\nname = 'BADGE'\nkeys = ['badge(_id)?']\n").unwrap();
        let mut record = LogRecord::new(1);
        record.body(r#"door {"badgeId": 4417, "door": "east"}"#).string_attribute("badge.id", "blue one").int_attribute("staff.badge", 4417);
        let request = logs_request(&Resource::new(), &Scope::unnamed(), &[record]);
        let redaction = super::redact_request(&policy, &Detector::patterns_only(0), Signal::Logs, &request, Mode::Redact).unwrap();
        let redacted = String::from_utf8_lossy(&redaction.body).to_string();
        assert!(redacted.contains(r#"door {"badgeId":"<BADGE>","door":"east"}"#) && !redacted.contains("blue one"), "{redacted}");
        assert_eq!(redacted.matches("<BADGE>").count(), 3);
        assert!(redaction.findings.keys().all(|key| key.entity == "BADGE" && key.detector == engine::POLICY_RECOGNIZER));
        assert_eq!(redaction.findings.len(), 3);
    }
}

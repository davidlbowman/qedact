//! Redacting a request, and the findings that report what was redacted.
//!
//! Redaction takes two walks over the request. The first collects every distinct text, which
//! the detector takes in one batch. The second replaces each detection with its entity, as
//! `<PERSON>`, replaces values under sensitive keys whole with `<REDACTED>`, and records a
//! finding for each. A finding says what was found, where, and in which service and trace, never
//! the value.
//!
//! Text with JSON in it, as when an app logs an object, is taken apart: scanned as one text, a
//! JSON dump confuses the name models, whose detections run across the punctuation and swallow
//! the whole object. Each string in the JSON is scanned on its own, its keys get the same rules
//! as attribute keys, and the JSON is written back, still valid, only if something changed.

use std::collections::{BTreeMap, HashMap, HashSet};

use json::Value;
use otlp::{Context, KeyRule, Visitor};

use engine::{self as detect, Hit};
use engine::Policy;

/// What a value under a sensitive key becomes.
pub use engine::REDACTED;

/// The text before the JSON, and the JSON, when the text from its first `{` or `[` on is JSON.
pub fn split(text: &str) -> Option<(&str, Value)> {
    let start = text.find(['{', '['])?;
    let value = json::parse(&text[start..]).ok()?;
    Some((&text[..start], value))
}

fn rule(policy: &Policy, key: &str) -> KeyRule {
    if policy.redacts_key(key) {
        KeyRule::Redact
    } else if policy.skips_key(key) {
        KeyRule::Skip
    } else {
        KeyRule::Scan
    }
}

/// The first walk: every distinct text, in the order first seen.
pub struct Collect<'a> {
    policy: &'a Policy,
    seen: HashSet<String>,
    pub texts: Vec<String>,
}

impl<'a> Collect<'a> {
    pub fn new(policy: &'a Policy) -> Collect<'a> {
        Collect { policy, seen: HashSet::new(), texts: Vec::new() }
    }

    fn add(&mut self, text: &str) {
        if !text.is_empty() && !self.seen.contains(text) {
            self.seen.insert(text.to_string());
            self.texts.push(text.to_string());
        }
    }

    fn json(&mut self, value: &Value) {
        match value {
            Value::String(s) => self.add(s),
            Value::Array(items) => {
                for item in items {
                    self.json(item);
                }
            }
            Value::Object(members) => {
                for (k, v) in members {
                    if !self.policy.redacts_key(k) {
                        self.json(v);
                    }
                }
            }
            _ => {}
        }
    }
}

impl<'a> Visitor for Collect<'a> {
    fn key_rule(&self, key: &str) -> KeyRule {
        rule(self.policy, key)
    }

    fn visit_text(&mut self, ctx: &Context, _: &str, text: &str) -> Option<String> {
        // Where in the code it came from goes into findings, so it is scanned too.
        self.add(&ctx.code_location);
        match split(text) {
            Some((prefix, value)) => {
                self.add(prefix);
                self.json(&value);
            }
            None => self.add(text),
        }
        None
    }

    fn visit_key(&mut self, ctx: &Context, _: &str, key: &str) -> Option<String> {
        self.add(&ctx.code_location);
        self.add(key);
        None
    }

    fn redaction(&mut self, ctx: &Context, _: &str) -> Option<String> {
        self.add(&ctx.code_location);
        None
    }
}

/// What a finding is grouped by: one finding per kind of identifier, field and source.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Where {
    pub signal: &'static str,
    pub service: String,
    pub instance: String,
    pub field: String,
    /// Where in the app's code it was logged, as the record's `code.*` attributes say, with
    /// anything detected in it redacted; empty if it doesn't say.
    pub code: String,
    pub entity: String,
    pub detector: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub count: u64,
    pub score: f64,
    /// The first span or log record it was found in, in hex.
    pub trace_id: String,
    pub span_id: String,
}

/// The second walk: applies the detections and records findings.
pub struct Apply<'a> {
    policy: &'a Policy,
    hits: HashMap<String, Vec<Hit>>,
    /// False in flag mode: findings are recorded and nothing is changed.
    redact: bool,
    pub findings: BTreeMap<Where, Finding>,
}

impl<'a> Apply<'a> {
    pub fn new(policy: &'a Policy, texts: Vec<String>, hits: Vec<Vec<Hit>>, redact: bool) -> Apply<'a> {
        Apply { policy, hits: texts.into_iter().zip(hits).collect(), redact, findings: BTreeMap::new() }
    }

    fn record(&mut self, ctx: &Context, field: &str, entity: &str, detector: &str, n: u64, score: f64) {
        let at = Where {
            signal: ctx.signal.name(),
            service: ctx.service.clone(),
            instance: ctx.instance.clone(),
            field: field.to_string(),
            code: self.location(&ctx.code_location),
            entity: entity.to_string(),
            detector: detector.to_string(),
        };
        let f = self.findings.entry(at).or_insert_with(|| Finding { count: 0, score: 0.0, trace_id: ctx.trace_id.clone(), span_id: ctx.span_id.clone() });
        f.count += n;
        if score > f.score {
            f.score = score;
        }
    }

    /// A code location as a finding may carry it: with its detections redacted, in flag mode
    /// too, since a finding never holds a value. A path can hold a user's name.
    fn location(&self, code: &str) -> String {
        match self.hits.get(code) {
            Some(hits) if !hits.is_empty() => detect::redact(code, hits),
            _ => code.to_string(),
        }
    }

    /// The text with its detections applied, if any; in a key, only those it accepts there.
    fn apply(&mut self, text: &str, field: &str, ctx: &Context, in_key: bool) -> Option<String> {
        let found = self.hits.get(text)?;
        let hits: Vec<Hit> = found.iter().filter(|h| !in_key || self.policy.accepts_in_key(&h.entity)).cloned().collect();
        if hits.is_empty() {
            return None;
        }
        // One finding for each entity and detector, with the count and the highest score.
        let mut tally: BTreeMap<(String, String), (u64, f64)> = BTreeMap::new();
        for h in &hits {
            let e = tally.entry((h.entity.clone(), h.detector.clone())).or_insert((0, 0.0));
            e.0 += 1;
            if h.score > e.1 {
                e.1 = h.score;
            }
        }
        for ((entity, detector), (n, score)) in tally {
            self.record(ctx, field, &entity, &detector, n, score);
        }
        if self.redact { Some(detect::redact(text, &hits)) } else { None }
    }

    /// Applies detections and key rules to each string of a JSON value. Whether it changed.
    fn json(&mut self, value: &mut Value, field: &str, ctx: &Context) -> bool {
        match value {
            Value::String(s) => match self.apply(s, field, ctx, false) {
                Some(new) => {
                    *s = new;
                    true
                }
                None => false,
            },
            Value::Array(items) => {
                let at = format!("{field}[]");
                let mut changed = false;
                for item in items.iter_mut() {
                    changed |= self.json(item, &at, ctx);
                }
                changed
            }
            Value::Object(members) => {
                let mut changed = false;
                for (key, v) in members.iter_mut() {
                    let at = format!("{field}[{key}]");
                    if self.policy.redacts_key(key) {
                        let empty = match v {
                            Value::Null => true,
                            Value::String(s) => s.is_empty() || s == REDACTED,
                            _ => false,
                        };
                        if !empty {
                            self.record(ctx, &at, "SENSITIVE_KEY", "policy.keys.redact", 1, 1.0);
                            if self.redact {
                                *v = Value::String(REDACTED.to_string());
                                changed = true;
                            }
                        }
                    } else {
                        changed |= self.json(v, &at, ctx);
                    }
                }
                changed
            }
            _ => false,
        }
    }
}

impl<'a> Visitor for Apply<'a> {
    fn key_rule(&self, key: &str) -> KeyRule {
        rule(self.policy, key)
    }

    fn visit_text(&mut self, ctx: &Context, field: &str, text: &str) -> Option<String> {
        let Some((prefix, mut value)) = split(text) else {
            return self.apply(text, field, ctx, false);
        };
        let new_prefix = self.apply(prefix, field, ctx, false);
        let changed = self.json(&mut value, &format!("{field}.json"), ctx);
        // Written back only when something changed, so clean JSON keeps its formatting.
        if new_prefix.is_none() && !changed {
            return None;
        }
        let mut out = new_prefix.unwrap_or_else(|| prefix.to_string());
        json::write(&mut out, &value);
        Some(out)
    }

    fn visit_key(&mut self, ctx: &Context, field: &str, key: &str) -> Option<String> {
        self.apply(key, field, ctx, true)
    }

    fn redaction(&mut self, ctx: &Context, field: &str) -> Option<String> {
        self.record(ctx, field, "SENSITIVE_KEY", "policy.keys.redact", 1, 1.0);
        if self.redact { Some(REDACTED.to_string()) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use otlp::{Message, Signal};

    fn person(start: usize, end: usize) -> Hit {
        Hit { start, end, entity: "PERSON".to_string(), score: 0.9, detector: "test".to_string() }
    }

    /// A log request whose body is `body`, with an attribute `patient.mrn`.
    fn request(body: &str) -> Vec<u8> {
        let mut any = Message::new();
        any.string(1, body);
        let mut record = Message::new();
        record.message(5, &any).string_attribute(6, "patient.mrn", "48213977");
        let mut scope = Message::new();
        scope.message(2, &record);
        let mut resource = Message::new();
        resource.string_attribute(1, "service.name", "api");
        let mut rl = Message::new();
        rl.message(1, &resource).message(2, &scope);
        let mut req = Message::new();
        req.message(1, &rl);
        req.into_bytes()
    }

    fn run(body: &str, hits_for: &dyn Fn(&str) -> Vec<Hit>, redact: bool) -> (String, BTreeMap<Where, Finding>) {
        let policy = Policy::parse(crate::shipped::SHIPPED).unwrap();
        let bytes = request(body);
        let mut collect = Collect::new(&policy);
        otlp::rewrite(Signal::Logs, &bytes, &mut collect).unwrap();
        let hits: Vec<Vec<Hit>> = collect.texts.iter().map(|t| hits_for(t)).collect();
        let mut apply = Apply::new(&policy, collect.texts, hits, redact);
        let out = otlp::rewrite(Signal::Logs, &bytes, &mut apply).unwrap();
        (String::from_utf8_lossy(&out).to_string(), apply.findings)
    }

    #[test]
    fn json_in_a_log_line_is_redacted_value_by_value() {
        let body = r#"loaded patient {"name":"Ada Okafor","ssn":"123-45-6789","lab":"CMP"}"#;
        let (out, findings) = run(body, &|t| if t == "Ada Okafor" { vec![person(0, 10)] } else { vec![] }, true);
        assert!(out.contains(r#"loaded patient {"name":"<PERSON>","ssn":"<REDACTED>","lab":"CMP"}"#), "{out}");
        assert!(!out.contains("48213977"));
        let fields: Vec<&str> = findings.keys().map(|w| w.field.as_str()).collect();
        assert!(fields.contains(&"log.body.json[name]"));
        assert!(fields.contains(&"log.body.json[ssn]"));
        assert!(fields.contains(&"log.attributes[patient.mrn]"));
        assert!(findings.keys().all(|w| w.service == "api"));
    }

    #[test]
    fn findings_say_where_in_the_code_with_names_redacted() {
        let mut any = Message::new();
        any.string(1, "results for Ada Okafor");
        let mut record = Message::new();
        record.message(5, &any).string_attribute(6, "code.file.path", "/home/aokafor/app/labs.py").int_attribute(6, "code.line.number", 88);
        let mut scope = Message::new();
        scope.message(2, &record);
        let mut rl = Message::new();
        rl.message(2, &scope);
        let mut req = Message::new();
        req.message(1, &rl);
        let bytes = req.into_bytes();
        let policy = Policy::parse(crate::shipped::SHIPPED).unwrap();
        let mut collect = Collect::new(&policy);
        otlp::rewrite(Signal::Logs, &bytes, &mut collect).unwrap();
        let location = "/home/aokafor/app/labs.py:88";
        assert!(collect.texts.iter().any(|t| t == location), "{:?}", collect.texts);
        let hits: Vec<Vec<Hit>> = collect
            .texts
            .iter()
            .map(|t| match t.as_str() {
                "results for Ada Okafor" => vec![person(12, 22)],
                t if t == location => vec![person(6, 13)],
                _ => vec![],
            })
            .collect();
        // Flag mode, which changes nothing in the data, still keeps the name out of findings.
        let mut apply = Apply::new(&policy, collect.texts, hits, false);
        otlp::rewrite(Signal::Logs, &bytes, &mut apply).unwrap();
        let codes: Vec<&str> = apply.findings.keys().map(|w| w.code.as_str()).collect();
        assert!(codes.contains(&"/home/<PERSON>/app/labs.py:88"), "{codes:?}");
        assert!(!codes.iter().any(|c| c.contains("aokafor")));
    }

    #[test]
    fn flag_mode_records_and_changes_nothing() {
        let body = "results for Ada Okafor";
        let (out, findings) = run(body, &|t| if t == body { vec![person(12, 22)] } else { vec![] }, false);
        assert!(out.contains(body) && out.contains("48213977"));
        assert_eq!(findings.len(), 2);
    }

    #[test]
    fn splits_json_from_text() {
        assert!(split("no json here").is_none());
        assert!(split("broken {json").is_none());
        let (prefix, v) = split("x [1, \"a\"]").unwrap();
        assert_eq!(prefix, "x ");
        assert_eq!(v.as_array().map(|a| a.len()), Some(2));
    }
}

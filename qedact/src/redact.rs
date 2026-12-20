//! Redacting a request, and the findings that report what was redacted.
//!
//! Redaction takes two walks over the request. The first collects every distinct text, which
//! goes to Presidio in batches. The second replaces each detection with its entity type, as
//! `<PERSON>`, replaces values under sensitive keys whole with `<REDACTED>`, and records a
//! finding for each. A finding says what was found, where and in which service and trace, never
//! the value.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::common::v1::{
    AnyValue, InstrumentationScope, KeyValue, any_value::Value,
};
use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs, SeverityNumber};
use opentelemetry_proto::tonic::resource::v1::Resource;

use crate::detect::{self, Hit};
use crate::json;
use crate::otlp::{Ctx, Visitor};
use crate::policy::Policy;

/// The first walk: every distinct text, in the order first seen. Text with JSON in it gives
/// the text before the JSON, and each string in the JSON.
pub struct Collect<'a> {
    policy: &'a Policy,
    seen: HashSet<String>,
    pub texts: Vec<String>,
}

impl<'a> Collect<'a> {
    pub fn new(policy: &'a Policy) -> Self {
        Collect {
            policy,
            seen: HashSet::new(),
            texts: Vec::new(),
        }
    }

    fn add(&mut self, text: &str) {
        if !text.is_empty() && !self.seen.contains(text) {
            self.seen.insert(text.to_owned());
            self.texts.push(text.to_owned());
        }
    }
}

impl Visitor for Collect<'_> {
    fn text(&mut self, text: &mut String, _: &str, _: &Ctx) {
        match json::split(text) {
            Some((prefix, value)) => {
                self.add(prefix);
                let policy = self.policy;
                let mut found = Vec::new();
                json::strings(&value, &|k| policy.redacts_key(k), &mut |s| {
                    found.push(s.to_owned());
                });
                for s in found {
                    self.add(&s);
                }
            }
            None => self.add(text),
        }
    }

    fn key(&mut self, key: &mut String, field: &str, ctx: &Ctx) {
        self.text(key, field, ctx);
    }

    fn sensitive(&mut self, _: &mut AnyValue, _: &str, _: &Ctx) {}
}

/// What a finding is grouped by: one finding per kind of identifier, field and source.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Where {
    pub signal: &'static str,
    pub service: String,
    pub instance: String,
    pub field: String,
    pub entity: String,
    pub detector: String,
}

pub struct Finding {
    pub count: u64,
    pub score: f64,
    /// The first span or log record it was found in.
    pub trace_id: Vec<u8>,
    pub span_id: Vec<u8>,
}

/// The second walk: applies the detections and records findings.
pub struct Apply<'a> {
    policy: &'a Policy,
    hits: HashMap<String, Arc<Vec<Hit>>>,
    /// False in flag mode: findings are recorded and nothing is changed.
    redact: bool,
    pub findings: BTreeMap<Where, Finding>,
}

/// What a value under a sensitive key becomes.
pub const REDACTED: &str = "<REDACTED>";

impl<'a> Apply<'a> {
    pub fn new(
        policy: &'a Policy,
        texts: Vec<String>,
        hits: Vec<Arc<Vec<Hit>>>,
        redact: bool,
    ) -> Self {
        Apply {
            policy,
            hits: texts.into_iter().zip(hits).collect(),
            redact,
            findings: BTreeMap::new(),
        }
    }

    fn record(&mut self, ctx: &Ctx, field: &str, entity: &str, detector: &str, n: u64, score: f64) {
        let at = Where {
            signal: ctx.signal,
            service: ctx.service.clone(),
            instance: ctx.instance.clone(),
            field: field.to_owned(),
            entity: entity.to_owned(),
            detector: detector.to_owned(),
        };
        let f = self.findings.entry(at).or_insert_with(|| Finding {
            count: 0,
            score: 0.0,
            trace_id: ctx.trace_id.clone(),
            span_id: ctx.span_id.clone(),
        });
        f.count += n;
        f.score = f.score.max(score);
    }
}

impl Apply<'_> {
    fn apply(&mut self, text: &mut String, field: &str, ctx: &Ctx, in_key: bool) {
        let Some(hits) = self.hits.get(text.as_str()).cloned() else {
            return;
        };
        let hits: Vec<Hit> = hits
            .iter()
            .filter(|h| !in_key || self.policy.accepts_in_key(&h.entity))
            .cloned()
            .collect();
        if hits.is_empty() {
            return;
        }
        for ((entity, recognizer), (n, score)) in detect::tally(&hits) {
            self.record(ctx, field, entity, recognizer, n, score);
        }
        if self.redact {
            *text = detect::redact(text, &hits);
        }
    }

    /// Applies detections and key rules to each string of a JSON value. Whether it changed.
    fn json(&mut self, value: &mut serde_json::Value, field: &str, ctx: &Ctx) -> bool {
        use serde_json::Value as J;
        match value {
            J::String(s) => {
                let old = s.clone();
                self.apply(s, field, ctx, false);
                *s != old
            }
            J::Array(items) => {
                let at = format!("{field}[]");
                let mut changed = false;
                for item in items {
                    changed |= self.json(item, &at, ctx);
                }
                changed
            }
            J::Object(fields) => {
                let mut changed = false;
                for (key, v) in fields.iter_mut() {
                    let at = format!("{field}[{key}]");
                    if self.policy.redacts_key(key) {
                        let empty = v.is_null()
                            || v.as_str().is_some_and(|s| s.is_empty() || s == REDACTED);
                        if !empty {
                            self.record(ctx, &at, "SENSITIVE_KEY", "policy.keys.redact", 1, 1.0);
                            if self.redact {
                                *v = J::String(REDACTED.to_owned());
                                changed = true;
                            }
                        }
                    } else {
                        changed |= self.json(v, &at, ctx);
                    }
                }
                changed
            }
            J::Null | J::Bool(_) | J::Number(_) => false,
        }
    }
}

impl Visitor for Apply<'_> {
    fn text(&mut self, text: &mut String, field: &str, ctx: &Ctx) {
        let Some((prefix, mut value)) = json::split(text) else {
            self.apply(text, field, ctx, false);
            return;
        };
        let mut prefix = prefix.to_owned();
        let before = prefix.clone();
        self.apply(&mut prefix, field, ctx, false);
        let changed = self.json(&mut value, &format!("{field}.json"), ctx);
        // Written back only when something changed, so clean JSON keeps its formatting.
        if prefix != before || changed {
            *text = prefix + &serde_json::to_string(&value).expect("JSON from serde_json");
        }
    }

    fn key(&mut self, key: &mut String, field: &str, ctx: &Ctx) {
        self.apply(key, field, ctx, true);
    }

    fn sensitive(&mut self, value: &mut AnyValue, field: &str, ctx: &Ctx) {
        let empty = match &value.value {
            None => true,
            Some(Value::StringValue(s)) => s.is_empty() || s == REDACTED,
            _ => false,
        };
        if !empty {
            self.record(ctx, field, "SENSITIVE_KEY", "policy.keys.redact", 1, 1.0);
            if self.redact {
                value.value = Some(Value::StringValue(REDACTED.to_owned()));
            }
        }
    }
}

/// The findings as OTLP log records of the service `qedact`, linked to the trace each was
/// found in.
pub fn findings_request(
    findings: &BTreeMap<Where, Finding>,
    instance: &str,
    now: u64,
    redacted: bool,
) -> ExportLogsServiceRequest {
    let s = |v: &str| AnyValue {
        value: Some(Value::StringValue(v.to_owned())),
    };
    let kv = |k: &str, v: AnyValue| KeyValue {
        key: k.to_owned(),
        value: Some(v),
        ..Default::default()
    };
    let records = findings
        .iter()
        .map(|(at, f)| LogRecord {
            time_unix_nano: now,
            observed_time_unix_nano: now,
            severity_number: SeverityNumber::Warn as i32,
            severity_text: "WARN".into(),
            event_name: "qedact.finding".into(),
            body: Some(s(&format!(
                "{} {} {} in {} of {}",
                if redacted { "redacted" } else { "found" },
                f.count,
                at.entity,
                at.field,
                if at.service.is_empty() {
                    "an unnamed service"
                } else {
                    &at.service
                }
            ))),
            attributes: vec![
                kv("qedact.entity", s(&at.entity)),
                kv("qedact.field", s(&at.field)),
                kv("qedact.detector", s(&at.detector)),
                kv("qedact.signal", s(at.signal)),
                kv(
                    "qedact.action",
                    s(if redacted { "redacted" } else { "flagged" }),
                ),
                kv("qedact.source.service", s(&at.service)),
                kv("qedact.source.instance", s(&at.instance)),
                kv(
                    "qedact.count",
                    AnyValue {
                        value: Some(Value::IntValue(f.count as i64)),
                    },
                ),
                kv(
                    "qedact.score",
                    AnyValue {
                        value: Some(Value::DoubleValue((f.score * 100.0).round() / 100.0)),
                    },
                ),
            ],
            trace_id: f.trace_id.clone(),
            span_id: f.span_id.clone(),
            ..Default::default()
        })
        .collect();
    ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            resource: Some(Resource {
                attributes: vec![
                    kv("service.name", s("qedact")),
                    kv("service.instance.id", s(instance)),
                ],
                ..Default::default()
            }),
            scope_logs: vec![ScopeLogs {
                scope: Some(InstrumentationScope {
                    name: "qedact".into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                    ..Default::default()
                }),
                log_records: records,
                ..Default::default()
            }],
            ..Default::default()
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(start: usize, end: usize) -> Hit {
        Hit {
            start,
            end,
            entity: "PERSON".into(),
            score: 0.9,
            recognizer: "test".into(),
        }
    }

    #[test]
    fn json_in_a_log_line_is_redacted_value_by_value() {
        let policy = Policy::parse(include_str!("../../deploy/qedact.toml")).unwrap();
        let line = r#"loaded patient {"name":"Ada Okafor","ssn":"512-44-8823","visits":[{"by":"Dr Lee"}],"n":1}"#;
        let mut collect = Collect::new(&policy);
        let ctx = Ctx::default();
        collect.text(&mut line.to_owned(), "log.body", &ctx);
        // The SSN is under a sensitive key, so it isn't sent for detection.
        assert_eq!(collect.texts, ["loaded patient ", "Ada Okafor", "Dr Lee"]);

        let hits = vec![
            Arc::new(vec![]),
            Arc::new(vec![person(0, 10)]),
            Arc::new(vec![person(3, 6)]),
        ];
        let mut apply = Apply::new(&policy, collect.texts, hits, true);
        let mut text = line.to_owned();
        apply.text(&mut text, "log.body", &ctx);
        assert_eq!(
            text,
            r#"loaded patient {"name":"<PERSON>","ssn":"<REDACTED>","visits":[{"by":"Dr <PERSON>"}],"n":1}"#
        );
        let fields: Vec<&str> = apply.findings.keys().map(|w| w.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "log.body.json[name]",
                "log.body.json[ssn]",
                "log.body.json[visits][][by]"
            ]
        );
    }

    #[test]
    fn flag_mode_records_and_changes_nothing() {
        let policy = Policy::parse(include_str!("../../deploy/qedact.toml")).unwrap();
        let line = r#"{"ssn":"512-44-8823"}"#;
        let mut apply = Apply::new(&policy, vec![], vec![], false);
        let mut text = line.to_owned();
        apply.text(&mut text, "log.body", &Ctx::default());
        assert_eq!(text, line);
        assert_eq!(apply.findings.len(), 1);
    }
}

//! The texts that qedact gives the detector for a request: a copy of the first walk in
//! `qedact/redact.rs` (`Collect`), so the engine benchmark sees exactly the batches the service
//! would. Keep it in step with that file.

use std::collections::HashSet;

use engine::Policy;
use json::Value;
use otlp::{Context, KeyRule, Signal, Visitor};

/// The text before the JSON, and the JSON, when the text from its first `{` or `[` on is JSON.
fn split(text: &str) -> Option<(&str, Value)> {
    let start = text.find(['{', '['])?;
    let value = json::parse(&text[start..]).ok()?;
    Some((&text[..start], value))
}

struct Collect<'a> {
    policy: &'a Policy,
    seen: HashSet<String>,
    texts: Vec<String>,
}

impl<'a> Collect<'a> {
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
        if self.policy.redacts_key(key) {
            KeyRule::Redact
        } else if self.policy.skips_key(key) {
            KeyRule::Skip
        } else {
            KeyRule::Scan
        }
    }

    fn visit_text(&mut self, ctx: &Context, _: &str, text: &str) -> Option<String> {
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

/// The distinct texts of a request, in the order first seen, as qedact batches them.
pub fn texts(policy: &Policy, signal: Signal, body: &[u8]) -> Result<Vec<String>, String> {
    let mut c = Collect { policy, seen: HashSet::new(), texts: Vec::new() };
    otlp::rewrite(signal, body, &mut c).map_err(|e| format!("{e:?}"))?;
    Ok(c.texts)
}

use crate::context::Context;
use crate::walk::{rewrite, KeyRule, Visitor};
use crate::Signal;

struct Recorder {
    describe: fn(&Context, &str, &str) -> String,
    seen: Vec<String>,
}

impl Visitor for Recorder {
    fn key_rule(&self, _: &str) -> KeyRule {
        KeyRule::Scan
    }
    fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String> {
        self.seen.push((self.describe)(context, field, text));
        None
    }
    fn visit_key(&mut self, _: &Context, _: &str, _: &str) -> Option<String> {
        None
    }
    fn redaction(&mut self, _: &Context, _: &str) -> Option<String> {
        None
    }
}

pub fn rewrite_and_describe(signal: Signal, request: &[u8], describe: fn(&Context, &str, &str) -> String) -> (Vec<u8>, Vec<String>) {
    let mut recorder = Recorder { describe, seen: Vec::new() };
    let rewritten = rewrite(signal, request, &mut recorder).unwrap();
    (rewritten, recorder.seen)
}

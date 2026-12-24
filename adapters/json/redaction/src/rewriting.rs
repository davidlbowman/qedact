use std::collections::{HashMap, HashSet};

use engine::Hit;
use findings::SENSITIVE_KEY_ENTITY;
use json::Value;
use prompt_redaction::stand_ins::{replacements_named, written, StandInKey, StandIns, TagForm};

use crate::{Document, Inspected, Part};

#[derive(Clone, Copy)]
pub enum Replacement<'key> {
    Labels,
    StandIns(&'key StandInKey),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Replace,
    Null,
    Keep,
}

enum Outcome {
    Text,
    Number,
    Null,
}

enum Namer<'key> {
    Labels,
    StandIns(StandIns<'key>),
}

impl Namer<'_> {
    fn name(&mut self, entity: &str, original: &str, form: TagForm) -> String {
        match self {
            Namer::Labels if entity == SENSITIVE_KEY_ENTITY => engine::REDACTED.to_string(),
            Namer::Labels => format!("<{entity}>"),
            Namer::StandIns(stand_ins) => written(&stand_ins.tag_for(entity, original), form),
        }
    }

    fn renamed(&mut self, name: &str, hits: &[Hit]) -> String {
        let pieces: Vec<(usize, usize, Vec<u8>)> =
            hits.iter().map(|hit| (hit.start, hit.end, self.name(&hit.entity, name.get(hit.start..hit.end).unwrap_or(""), TagForm::Bare).into_bytes())).collect();
        String::from_utf8(splice::redact(name.as_bytes(), &pieces, engine::REDACTED.as_bytes())).unwrap_or_else(|_| engine::REDACTED.to_string())
    }
}

fn free_name(wanted: String, taken: &mut HashSet<String>, last_number: &mut HashMap<String, usize>) -> String {
    if taken.insert(wanted.clone()) {
        return wanted;
    }
    let number = last_number.entry(wanted.clone()).or_insert(1);
    loop {
        *number += 1;
        let numbered = format!("{wanted}_{number}");
        if taken.insert(numbered.clone()) {
            return numbered;
        }
    }
}

impl Inspected {
    fn new_names(&self, members: &[(String, Value)], namer: &mut Namer) -> HashMap<String, String> {
        let mut new_names = HashMap::new();
        if members.iter().all(|(name, _)| self.names.renaming_hits(name).is_empty()) {
            return new_names;
        }
        let mut taken: HashSet<String> = members.iter().map(|(name, _)| name.clone()).collect();
        let mut last_number = HashMap::new();
        for (name, _) in members {
            let hits = self.names.renaming_hits(name);
            if !hits.is_empty() && !new_names.contains_key(name) {
                let renamed = namer.renamed(name, hits);
                new_names.insert(name.clone(), free_name(renamed, &mut taken, &mut last_number));
            }
        }
        new_names
    }

    fn finished(&self, value: Value, outcomes: &mut std::vec::IntoIter<Outcome>, namer: &mut Namer) -> Value {
        match value {
            Value::String(text) => match outcomes.next() {
                Some(Outcome::Number) => Value::Number(text),
                Some(Outcome::Null) => Value::Null,
                Some(Outcome::Text) => Value::String(text),
                None => Value::String(engine::REDACTED.to_string()),
            },
            Value::Array(items) => Value::Array(items.into_iter().map(|item| self.finished(item, outcomes, namer)).collect()),
            Value::Object(members) => {
                let new_names = self.new_names(&members, namer);
                Value::Object(
                    members
                        .into_iter()
                        .map(|(name, member)| {
                            let member = self.finished(member, outcomes, namer);
                            (new_names.get(&name).cloned().unwrap_or(name), member)
                        })
                        .collect(),
                )
            }
            other => other,
        }
    }

    fn rewritten(&self, document: &Document, changes: &[Change], namer: &mut Namer) -> Value {
        let mut pieces = Vec::with_capacity(document.texts.len());
        let mut outcomes = Vec::with_capacity(document.texts.len());
        for (text, change) in document.texts.iter().zip(changes) {
            let replaced: Vec<&Hit> = if *change == Change::Replace { text.scanned.hits.iter().collect() } else { Vec::new() };
            pieces.push(replacements_named(&text.leaf.text, &text.scanned, &replaced, &mut |hit, original| namer.name(&hit.entity, original, TagForm::Bracketed)));
            outcomes.push(match change {
                Change::Null => Outcome::Null,
                _ if text.slot.was_number && replaced.is_empty() => Outcome::Number,
                _ => Outcome::Text,
            });
        }
        let rewritten = request_texts::rewrite(&document.quoted, &request_texts::leaves_of(&document.quoted), &pieces);
        self.finished(rewritten, &mut outcomes.into_iter(), namer)
    }

    pub fn redacted(&self, replacement: Replacement, change_of: &dyn Fn(usize, usize) -> Change) -> Vec<Value> {
        let mut namer = match replacement {
            Replacement::Labels => Namer::Labels,
            Replacement::StandIns(key) => Namer::StandIns(StandIns::new(key)),
        };
        let mut redacted = Vec::with_capacity(self.documents.len());
        for (number, document) in self.documents.iter().enumerate() {
            let mut changes = vec![Change::Replace; document.texts.len()];
            for (position, found) in self.found[number].iter().enumerate().filter(|(_, found)| found.part == Part::Value) {
                changes[found.place] = change_of(number, position);
            }
            redacted.push(self.rewritten(document, &changes, &mut namer));
        }
        redacted
    }
}

mod names;
mod places;
mod reading;
mod rewriting;
#[cfg(test)]
mod tests;

use engine::{Detector, Hit, Policy, Stats, TextOrigin};
use findings::{Action, FindingKey, Findings, Trace};
use json::Value;
use prompt_redaction::scan::{analyze, ScannedText, SENSITIVE_KEY_DETECTOR, SENSITIVE_KEY_ENTITY};
use request_texts::Leaf;

use names::Names;
use reading::{Slot, Texts};

pub use names::hits_that_rename;
pub use request_texts::Step;
pub use rewriting::{Change, Replacement};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    PathsTooLong,
    TextsMiscounted,
}

impl Refusal {
    pub fn reason(self) -> &'static str {
        match self {
            Refusal::PathsTooLong => "its member names are too long, or its values nested too deeply, for how many values it has",
            Refusal::TextsMiscounted => "its texts couldn't be matched to their places",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Value,
    Name,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Value => "value",
            Part::Name => "name",
        }
    }
}

pub struct Found {
    pub place: usize,
    pub part: Part,
    pub path: String,
    pub field: String,
    pub steps: Vec<Step>,
    pub hit: Hit,
}

struct Text {
    leaf: Leaf,
    slot: Slot,
    scanned: ScannedText,
}

struct Document {
    quoted: Value,
    texts: Vec<Text>,
}

pub struct Inspected {
    originals: Vec<Value>,
    documents: Vec<Document>,
    names: Names,
    pub found: Vec<Vec<Found>>,
    pub stats: Stats,
}

fn copied(steps: &[Step]) -> Vec<Step> {
    let copy = |step: &Step| match step {
        Step::Item(index) => Step::Item(*index),
        Step::Member(name) => Step::Member(name.clone()),
    };
    steps.iter().map(copy).collect()
}

fn whole(entity: &str, detector: &str, length: usize) -> Hit {
    Hit { start: 0, end: length, entity: entity.to_string(), score: 1.0, detector: detector.to_string() }
}

fn longest(hits: &[Hit]) -> Option<&Hit> {
    hits.iter().max_by_key(|hit| hit.end - hit.start)
}

fn sensitive_hit(policy: &Policy, slot: &Slot, length: usize, hits: &[Hit]) -> Hit {
    let defined = slot.sensitive_name.as_deref().and_then(|name| policy.entity_of_whole_value(name));
    match (defined, longest(hits)) {
        (Some(entity), _) => whole(entity, engine::POLICY_RECOGNIZER, length),
        (None, Some(hit)) => whole(&hit.entity, SENSITIVE_KEY_DETECTOR, length),
        (None, None) => whole(SENSITIVE_KEY_ENTITY, SENSITIVE_KEY_DETECTOR, length),
    }
}

fn settled(policy: &Policy, slot: &Slot, text: &str, scanned: ScannedText) -> ScannedText {
    if slot.sensitive_name.is_some() && !text.trim().is_empty() && text != engine::REDACTED {
        return ScannedText { hits: vec![sensitive_hit(policy, slot, text.len(), &scanned.hits)], shape: None };
    }
    match longest(&scanned.hits) {
        Some(hit) if slot.was_number => ScannedText { hits: vec![Hit { start: 0, end: text.len(), ..hit.clone() }], shape: None },
        _ => scanned,
    }
}

pub fn inspect(policy: &Policy, detector: &Detector, app: &str, documents: Vec<Value>) -> Result<Inspected, Refusal> {
    let mut names = Names::default();
    let mut read = Vec::with_capacity(documents.len());
    for document in &documents {
        read.push(reading::read(policy, &mut names, document)?);
    }
    let mut texts = Texts::default();
    let numbers: Vec<Vec<usize>> = read.iter().map(|(_, leaves, slots)| leaves.iter().zip(slots).map(|(leaf, slot)| texts.add(slot, &leaf.text)).collect()).collect();
    let first_name = texts.count();
    names.each(|name| texts.add_name(name));
    let origins: Vec<TextOrigin> = texts.fields.iter().map(|field| TextOrigin { service: app.to_string(), field: field.clone() }).collect();
    let (scanned, stats) = analyze(policy, detector, &texts.texts, &origins);
    names.settle(policy, &scanned[first_name..]);
    let mut inspected = Inspected { originals: Vec::new(), documents: Vec::with_capacity(read.len()), names, found: Vec::new(), stats };
    for ((quoted, leaves, slots), numbers) in read.into_iter().zip(numbers) {
        let texts = leaves
            .into_iter()
            .zip(slots)
            .zip(numbers)
            .map(|((leaf, slot), number)| {
                let scanned = settled(policy, &slot, &leaf.text, texts.within_value(number, &scanned[number]));
                Text { leaf, slot, scanned }
            })
            .collect();
        inspected.documents.push(Document { quoted, texts });
    }
    inspected.found = inspected.documents.iter().zip(&documents).map(|(document, original)| inspected.found_in(document, original)).collect();
    inspected.originals = documents;
    Ok(inspected)
}

impl Inspected {
    fn found_in(&self, document: &Document, original: &Value) -> Vec<Found> {
        let mut found = Vec::new();
        for (place, text) in document.texts.iter().enumerate() {
            if text.scanned.hits.is_empty() {
                continue;
            }
            let (path, field) = (places::path(&self.names, &text.leaf.path), places::field(&self.names, &text.leaf.path));
            found.extend(text.scanned.hits.iter().map(|hit| Found {
                place,
                part: Part::Value,
                path: path.clone(),
                field: field.clone(),
                steps: copied(&text.leaf.path),
                hit: hit.clone(),
            }));
        }
        if self.names.any_renamed() {
            self.find_in_names(original, &mut Vec::new(), &mut found);
        }
        found
    }

    fn find_in_names(&self, value: &Value, path: &mut Vec<Step>, found: &mut Vec<Found>) {
        match value {
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    path.push(Step::Item(index));
                    self.find_in_names(item, path, found);
                    path.pop();
                }
            }
            Value::Object(members) => {
                for (name, member) in members {
                    path.push(Step::Member(name.clone()));
                    for hit in self.names.renaming_hits(name) {
                        found.push(Found { place: 0, part: Part::Name, path: places::path(&self.names, path), field: places::field(&self.names, path), steps: copied(path), hit: hit.clone() });
                    }
                    self.find_in_names(member, path, found);
                    path.pop();
                }
            }
            _ => {}
        }
    }

    pub fn shows_name(&self, name: &str) -> bool {
        self.names.is_shown(name)
    }

    pub fn values_found(&self) -> usize {
        self.found.iter().map(Vec::len).sum()
    }

    pub fn originals(&self) -> &[Value] {
        &self.originals
    }
}

pub struct Reporting<'a> {
    pub signal: &'static str,
    pub app: &'a str,
    pub instance: &'a str,
    pub field_prefix: &'a str,
}

const NO_TRACE: Trace = Trace { trace_id: "", span_id: "" };

impl Reporting<'_> {
    pub fn add(&self, findings: &mut Findings, found: &Found, action: Action) {
        let key = FindingKey {
            signal: self.signal,
            service: self.app.to_string(),
            instance: self.instance.to_string(),
            field: format!("{}{}", self.field_prefix, found.field),
            redacted_code_location: String::new(),
            entity: found.hit.entity.clone(),
            detector: found.hit.detector.clone(),
            action,
        };
        findings::add(findings, key, &NO_TRACE, 1, found.hit.score);
    }
}

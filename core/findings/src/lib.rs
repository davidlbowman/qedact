pub mod export;
pub mod owners;
mod policy_table;
pub mod prompt_rules;

use std::collections::BTreeMap;

pub use engine::SENSITIVE_KEY_ENTITY;
use engine::Hit;

pub const SENSITIVE_KEY_DETECTOR: &str = "policy.keys.redact";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Redact,
    Flag,
}

impl Mode {
    pub fn redacts(self) -> bool {
        self == Mode::Redact
    }

    pub fn action(self) -> Action {
        match self {
            Mode::Redact => Action::Redacted,
            Mode::Flag => Action::Flagged,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Redacted,
    Flagged,
    Blocked,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::Redacted => "redacted",
            Action::Flagged => "flagged",
            Action::Blocked => "blocked",
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Action::Redacted => "redacted",
            Action::Flagged => "found",
            Action::Blocked => "blocked",
        }
    }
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
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub count: u64,
    pub highest_score: f64,
    pub first_trace_id: String,
    pub first_span_id: String,
}

pub type Findings = BTreeMap<FindingKey, Finding>;

pub struct Trace<'span> {
    pub trace_id: &'span str,
    pub span_id: &'span str,
}

impl Trace<'static> {
    pub const NONE: Trace<'static> = Trace { trace_id: "", span_id: "" };
}

pub fn add(findings: &mut Findings, key: FindingKey, trace: &Trace, count: u64, score: f64) {
    let finding = findings.entry(key).or_insert_with(|| Finding {
        count: 0,
        highest_score: 0.0,
        first_trace_id: trace.trace_id.to_string(),
        first_span_id: trace.span_id.to_string(),
    });
    finding.count += count;
    finding.highest_score = finding.highest_score.max(score);
}

pub struct Tally {
    pub entity: String,
    pub detector: String,
    pub count: u64,
    pub highest_score: f64,
}

pub fn tally(hits: &[Hit]) -> Vec<Tally> {
    let mut by_entity_and_detector: BTreeMap<(&str, &str), (u64, f64)> = BTreeMap::new();
    for hit in hits {
        let (count, highest_score) = by_entity_and_detector.entry((hit.entity.as_str(), hit.detector.as_str())).or_insert((0, 0.0));
        *count += 1;
        *highest_score = highest_score.max(hit.score);
    }
    by_entity_and_detector.into_iter().map(|((entity, detector), (count, highest_score))| Tally { entity: entity.to_string(), detector: detector.to_string(), count, highest_score }).collect()
}

pub fn values_found(findings: &Findings) -> u64 {
    findings.values().map(|finding| finding.count).sum()
}

pub fn values_redacted(findings: &Findings) -> u64 {
    findings.iter().filter(|(key, _)| key.action == Action::Redacted).map(|(_, finding)| finding.count).sum()
}

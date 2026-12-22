use std::time::{Duration, Instant};

use engine::{DetectionMode, Detector, Hit, Policy, TextOrigin, REDACTED};
use findings::SENSITIVE_KEY_DETECTOR;
use otlp_redaction::split_embedded_json;
use prompt_redaction::scan;
use prompt_redaction::stand_ins::{self, StandInKey, StandIns, TagForm};

use crate::coverage::{describe, present_models, Coverage};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Telemetry,
    Prompt,
    Strict,
}

impl View {
    pub fn from_name(name: &str) -> Option<View> {
        match name {
            "telemetry" => Some(View::Telemetry),
            "prompt" => Some(View::Prompt),
            "strict" => Some(View::Strict),
            _ => None,
        }
    }
}

pub struct Finding {
    pub hit: Hit,
    pub replacement: String,
}

pub struct Inspection {
    pub findings: Vec<Finding>,
    pub redacted: String,
    pub elapsed: Duration,
}

pub struct Inspector {
    detector: Detector,
    standard: Policy,
    strict: Policy,
    key: StandInKey,
    pub coverage: Coverage,
}

fn policy_that_remembers_nothing(text: &str, mode: DetectionMode) -> Result<Policy, String> {
    let mut policy = Policy::parse(text)?;
    policy.mode = mode;
    policy.template_cache = 0;
    policy.gate.known_after = 0;
    policy.slots.enabled = false;
    policy.slots.max_templates = 0;
    Ok(policy)
}

fn parts(text: &str, view: View) -> Vec<&str> {
    match split_embedded_json(text) {
        Some((prefix, _)) if view != View::Prompt && !prefix.is_empty() => vec![prefix, &text[prefix.len()..]],
        _ => vec![text],
    }
}

fn label(hit: &Hit) -> String {
    if hit.detector == SENSITIVE_KEY_DETECTOR {
        REDACTED.to_string()
    } else {
        format!("<{}>", hit.entity)
    }
}

impl Inspector {
    pub fn load(policy_text: &str, models_folder: &str) -> Result<Inspector, String> {
        let mut standard = policy_that_remembers_nothing(policy_text, DetectionMode::Standard)?;
        let strict = policy_that_remembers_nothing(policy_text, DetectionMode::Strict)?;
        standard.models = present_models(&standard.models, models_folder);
        let coverage = describe(&standard.models);
        let detector = if standard.models.is_empty() { Detector::patterns_only(0) } else { Detector::new(&standard, models_folder, 0)? };
        Ok(Inspector { detector, standard, strict, key: StandInKey::generate(), coverage })
    }

    pub fn inspect(&self, text: &str, view: View) -> Inspection {
        let started = Instant::now();
        let policy = if view == View::Strict { &self.strict } else { &self.standard };
        let texts: Vec<String> = parts(text, view).into_iter().map(str::to_string).collect();
        let origins = vec![TextOrigin::default(); texts.len()];
        let (scanned, _) = scan::analyze(policy, &self.detector, &texts, &origins);
        let mut stand_ins = StandIns::new(&self.key);
        let mut findings = Vec::new();
        let mut pieces = Vec::new();
        let mut part_start = 0;
        for (part, scanned) in texts.iter().zip(&scanned) {
            let hits: Vec<&Hit> = scanned.hits.iter().collect();
            let tagged = stand_ins::replacements(part, scanned, &hits, &mut stand_ins, TagForm::Bracketed);
            for (hit, (start, end, tag)) in hits.into_iter().zip(tagged) {
                let tag = String::from_utf8_lossy(&tag).into_owned();
                let replacement = match view {
                    View::Prompt => tag,
                    _ if tag.starts_with('"') => format!("\"{}\"", label(hit)),
                    _ => label(hit),
                };
                pieces.push((part_start + start, part_start + end, replacement.clone().into_bytes()));
                findings.push(Finding { hit: Hit { start: part_start + start, end: part_start + end, ..hit.clone() }, replacement });
            }
            part_start += part.len();
        }
        let redacted = splice::redact(text.as_bytes(), &pieces, REDACTED.as_bytes());
        Inspection { findings, redacted: String::from_utf8_lossy(&redacted).into_owned(), elapsed: started.elapsed() }
    }
}

use std::collections::BTreeSet;

use engine::{Detector, Hit, Policy, Stats, TextOrigin};
use findings::prompt_rules::PromptRules;
use findings::{Action, FindingKey, Findings, Mode, Trace};
use json::Value;

use crate::fields;
use crate::restore::Restoration;
use crate::scan;
use crate::stand_ins::{replacements, StandInKey, StandIns, TagForm};

pub const SIGNAL: &str = "prompts";
pub const ATTACHMENT_ENTITY: &str = "ATTACHMENT";
const ATTACHMENT_DETECTOR: &str = "prompts.attachments";

pub struct Caller<'a> {
    pub app: &'a str,
    pub instance: &'a str,
}

pub struct Inspection<'a> {
    pub policy: &'a Policy,
    pub detector: &'a Detector,
    pub rules: &'a PromptRules,
    pub mode: Mode,
    pub key: &'a StandInKey,
    pub caller: Caller<'a>,
}

pub struct ChatRedaction {
    pub body: Vec<u8>,
    pub findings: Findings,
    pub stats: Stats,
    pub restoration: Restoration,
    pub blocked: Vec<String>,
    pub streams: bool,
}

#[derive(Debug, PartialEq)]
pub enum ChatError {
    NotJson,
    NotAChatRequest(&'static str),
}

pub fn parse_chat_request(body: &[u8]) -> Result<Value, ChatError> {
    let text = std::str::from_utf8(body).map_err(|_| ChatError::NotJson)?;
    let request = json::parse(text).map_err(|_| ChatError::NotJson)?;
    if !matches!(request, Value::Object(_)) {
        return Err(ChatError::NotAChatRequest("the body must be a JSON object"));
    }
    match (request.get("messages"), request.get("prompt")) {
        (Some(Value::Array(_)), _) | (None, Some(Value::String(_))) => Ok(request),
        (Some(_), _) => Err(ChatError::NotAChatRequest("messages must be an array")),
        (None, _) => Err(ChatError::NotAChatRequest("a chat request needs messages or a prompt")),
    }
}

fn finding_key(caller: &Caller, field: &str, entity: &str, detector: &str, action: Action) -> FindingKey {
    FindingKey {
        signal: SIGNAL,
        service: caller.app.to_string(),
        instance: caller.instance.to_string(),
        field: field.to_string(),
        redacted_code_location: String::new(),
        entity: entity.to_string(),
        detector: detector.to_string(),
        action,
    }
}

const NO_TRACE: Trace = Trace { trace_id: "", span_id: "" };

pub fn redact_chat(body: &[u8], inspection: &Inspection) -> Result<ChatRedaction, ChatError> {
    let request = parse_chat_request(body)?;
    let streams = request.get("stream").and_then(Value::as_bool).unwrap_or(false);
    let attachments = fields::attachments(&request);
    let leaves = request_texts::leaves_of(&request);
    let scanned_leaves = request_texts::to_scan(&leaves, &fields::exempt_paths(), &fields::harmless_words(&request));
    let texts: Vec<String> = scanned_leaves.iter().map(|&leaf| leaves[leaf].text.clone()).collect();
    let origins: Vec<TextOrigin> =
        scanned_leaves.iter().map(|&leaf| TextOrigin { service: inspection.caller.app.to_string(), field: fields::finding_field(&request, &leaves[leaf]) }).collect();
    let (scanned, stats) = scan::analyze(inspection.policy, inspection.detector, &texts, &origins);
    let action_of = |hit: &Hit| inspection.rules.action_for(&hit.entity, inspection.mode);
    let blocks_attachments = !attachments.is_empty() && inspection.rules.blocks_attachments(inspection.mode);
    let mut blocked: BTreeSet<String> = scanned.iter().flat_map(|text| text.hits.iter()).filter(|hit| action_of(hit) == Action::Blocked).map(|hit| hit.entity.clone()).collect();
    if blocks_attachments {
        blocked.insert(ATTACHMENT_ENTITY.to_string());
    }
    let is_blocked = !blocked.is_empty();
    let mut findings = Findings::new();
    for (origin, scanned_text) in origins.iter().zip(&scanned) {
        for hit in &scanned_text.hits {
            let action = if is_blocked { Action::Blocked } else { action_of(hit) };
            findings::add(&mut findings, finding_key(&inspection.caller, &origin.field, &hit.entity, &hit.detector, action), &NO_TRACE, 1, hit.score);
        }
    }
    let attachment_action = if is_blocked { Action::Blocked } else { Action::Flagged };
    for field in &attachments {
        findings::add(&mut findings, finding_key(&inspection.caller, field, ATTACHMENT_ENTITY, ATTACHMENT_DETECTOR, attachment_action), &NO_TRACE, 1, 1.0);
    }
    if is_blocked {
        return Ok(ChatRedaction { body: Vec::new(), findings, stats, restoration: Restoration::default(), blocked: blocked.into_iter().collect(), streams });
    }
    let mut stand_ins = StandIns::new(inspection.key);
    let mut pieces: Vec<Vec<(usize, usize, Vec<u8>)>> = vec![Vec::new(); leaves.len()];
    for (&leaf, scanned_text) in scanned_leaves.iter().zip(&scanned) {
        let replaced: Vec<&Hit> = scanned_text.hits.iter().filter(|hit| action_of(hit) == Action::Redacted).collect();
        let form = if fields::is_identifier(&leaves[leaf]) { TagForm::Bare } else { TagForm::Bracketed };
        pieces[leaf] = replacements(&leaves[leaf].text, scanned_text, &replaced, &mut stand_ins, form);
    }
    let changed = pieces.iter().any(|pieces| !pieces.is_empty());
    let body = if changed { json::to_string(&request_texts::rewrite(&request, &pieces)).into_bytes() } else { body.to_vec() };
    Ok(ChatRedaction { body, findings, stats, restoration: Restoration::from_stand_ins(&stand_ins), blocked: Vec::new(), streams })
}

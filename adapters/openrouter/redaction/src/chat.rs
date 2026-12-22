use std::collections::BTreeSet;

use engine::{Detector, Hit, Policy, Stats, TextOrigin};
use findings::prompt_rules::PromptRules;
use findings::{Action, FindingKey, Findings, Mode, Trace};
use json::Value;

use crate::restore::Restoration;
use crate::scan::{self, ScannedText};
use crate::stand_ins::{stand_in, StandInKey, StandIns, TagForm};
use crate::values::{member_mut, text_member_mut};

pub const SIGNAL: &str = "prompts";
pub const ATTACHMENT_ENTITY: &str = "ATTACHMENT";
const ATTACHMENT_DETECTOR: &str = "prompts.attachments";
const KNOWN_ROLES: [&str; 5] = ["system", "developer", "user", "assistant", "tool"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlotKind {
    Text,
    ToolArguments,
    Identifier,
}

impl SlotKind {
    fn tag_form(self) -> TagForm {
        match self {
            SlotKind::Identifier => TagForm::Bare,
            SlotKind::Text | SlotKind::ToolArguments => TagForm::Bracketed,
        }
    }
}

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

pub struct SlotText {
    pub text: String,
    pub field: String,
    pub kind: SlotKind,
}

fn role_of(message: &Value) -> String {
    let role = message.get("role").and_then(Value::as_str).unwrap_or("");
    if KNOWN_ROLES.contains(&role) {
        role.to_string()
    } else {
        "other".to_string()
    }
}

fn visit_content(content: &mut Value, role: &str, visit: &mut dyn FnMut(&mut String, &str, SlotKind), attachments: &mut Vec<String>) {
    match content {
        Value::String(text) => visit(text, &format!("messages[{role}].content"), SlotKind::Text),
        Value::Array(parts) => {
            for part in parts.iter_mut() {
                let part_type = part.get("type").and_then(Value::as_str).unwrap_or("unknown").to_string();
                match text_member_mut(part, "text") {
                    Some(text) if part_type == "text" => visit(text, &format!("messages[{role}].content[text]"), SlotKind::Text),
                    _ => attachments.push(format!("messages[{role}].content[{part_type}]")),
                }
            }
        }
        _ => {}
    }
}

fn visit_message(message: &mut Value, visit: &mut dyn FnMut(&mut String, &str, SlotKind), attachments: &mut Vec<String>) {
    let role = role_of(message);
    if let Some(content) = member_mut(message, "content") {
        visit_content(content, &role, visit, attachments);
    }
    if let Some(reasoning) = text_member_mut(message, "reasoning") {
        visit(reasoning, &format!("messages[{role}].reasoning"), SlotKind::Text);
    }
    if let Some(name) = text_member_mut(message, "name") {
        visit(name, &format!("messages[{role}].name"), SlotKind::Identifier);
    }
    if let Some(Value::Array(calls)) = member_mut(message, "tool_calls") {
        for call in calls.iter_mut() {
            if let Some(arguments) = member_mut(call, "function").and_then(|function| text_member_mut(function, "arguments")) {
                visit(arguments, &format!("messages[{role}].tool_calls[].arguments"), SlotKind::ToolArguments);
            }
        }
    }
}

pub fn visit_slots(request: &mut Value, visit: &mut dyn FnMut(&mut String, &str, SlotKind)) -> Vec<String> {
    let mut attachments = Vec::new();
    if let Some(Value::Array(messages)) = member_mut(request, "messages") {
        for message in messages.iter_mut() {
            visit_message(message, visit, &mut attachments);
        }
    }
    if let Some(prompt) = text_member_mut(request, "prompt") {
        visit(prompt, "prompt", SlotKind::Text);
    }
    if let Some(user) = text_member_mut(request, "user") {
        visit(user, "user", SlotKind::Identifier);
    }
    attachments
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

pub fn slot_texts(request: &mut Value) -> (Vec<SlotText>, Vec<String>) {
    let mut slots = Vec::new();
    let attachments = visit_slots(request, &mut |text: &mut String, field: &str, kind: SlotKind| {
        slots.push(SlotText { text: text.clone(), field: field.to_string(), kind });
    });
    (slots, attachments)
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
    let mut request = parse_chat_request(body)?;
    let streams = request.get("stream").and_then(Value::as_bool).unwrap_or(false);
    let (slots, attachments) = slot_texts(&mut request);
    let texts: Vec<String> = slots.iter().map(|slot| slot.text.clone()).collect();
    let origins: Vec<TextOrigin> = slots.iter().map(|slot| TextOrigin { service: inspection.caller.app.to_string(), field: slot.field.clone() }).collect();
    let (scanned, stats) = scan::analyze(inspection.policy, inspection.detector, &texts, &origins);
    let action_of = |hit: &Hit| inspection.rules.action_for(&hit.entity, inspection.mode);
    let blocks_attachments = !attachments.is_empty() && inspection.rules.blocks_attachments(inspection.mode);
    let mut blocked: BTreeSet<String> = scanned.iter().flat_map(|text| text.hits.iter()).filter(|hit| action_of(hit) == Action::Blocked).map(|hit| hit.entity.clone()).collect();
    if blocks_attachments {
        blocked.insert(ATTACHMENT_ENTITY.to_string());
    }
    let is_blocked = !blocked.is_empty();
    let mut findings = Findings::new();
    for (slot, scanned_text) in slots.iter().zip(&scanned) {
        for hit in &scanned_text.hits {
            let action = if is_blocked { Action::Blocked } else { action_of(hit) };
            findings::add(&mut findings, finding_key(&inspection.caller, &slot.field, &hit.entity, &hit.detector, action), &NO_TRACE, 1, hit.score);
        }
    }
    let attachment_action = if is_blocked { Action::Blocked } else { Action::Flagged };
    for field in &attachments {
        findings::add(&mut findings, finding_key(&inspection.caller, field, ATTACHMENT_ENTITY, ATTACHMENT_DETECTOR, attachment_action), &NO_TRACE, 1, 1.0);
    }
    if is_blocked {
        return Ok(ChatRedaction { body: Vec::new(), findings, stats, restoration: Restoration::default(), blocked: blocked.into_iter().collect(), streams });
    }
    let key = inspection.key;
    let mut stand_ins = StandIns::new(key);
    let mut changed = false;
    let mut position = 0;
    visit_slots(&mut request, &mut |text: &mut String, _: &str, kind: SlotKind| {
        let scanned_text: &ScannedText = &scanned[position];
        position += 1;
        let replaced: Vec<&Hit> = scanned_text.hits.iter().filter(|hit| action_of(hit) == Action::Redacted).collect();
        if !replaced.is_empty() {
            *text = stand_in(text, scanned_text, &replaced, &mut stand_ins, kind.tag_form());
            changed = true;
        }
    });
    let body = if changed { json::to_string(&request).into_bytes() } else { body.to_vec() };
    Ok(ChatRedaction { body, findings, stats, restoration: Restoration::from_stand_ins(&stand_ins), blocked: Vec::new(), streams })
}

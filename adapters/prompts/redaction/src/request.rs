use std::borrow::Cow;
use std::collections::BTreeSet;

use engine::{Detector, Hit, Policy, Stats, TextOrigin};
use findings::prompt_rules::PromptRules;
use findings::{Action, FindingKey, Findings, Mode, Trace};
use json::Value;
use prompt_format::RequestFormat;
use request_texts::Leaf;

use crate::fields;
use crate::restore::Restoration;
use crate::scan::{self, ScannedText};
use crate::stand_ins::{replacements, StandInKey, StandIns, TagForm};

pub const SIGNAL: &str = "prompts";
pub const ATTACHMENT_ENTITY: &str = "ATTACHMENT";
const ATTACHMENT_DETECTOR: &str = "prompts.attachments";

pub struct Caller<'names> {
    pub app: &'names str,
    pub instance: &'names str,
}

pub struct Inspection<'adapter> {
    pub format: &'adapter RequestFormat,
    pub policy: &'adapter Policy,
    pub detector: &'adapter Detector,
    pub rules: &'adapter PromptRules,
    pub mode: Mode,
    pub key: &'adapter StandInKey,
    pub caller: Caller<'adapter>,
}

impl Inspection<'_> {
    fn action_for(&self, hit: &Hit) -> Action {
        self.rules.action_for(&hit.entity, self.mode)
    }
}

pub struct PromptRedaction<'body> {
    pub body: Cow<'body, [u8]>,
    pub findings: Findings,
    pub stats: Stats,
    pub restoration: Restoration,
    pub blocked: Vec<String>,
    pub streams: bool,
}

impl PromptRedaction<'_> {
    pub fn into_owned(self) -> PromptRedaction<'static> {
        PromptRedaction { body: Cow::Owned(self.body.into_owned()), ..self }
    }
}

#[derive(Debug, PartialEq)]
pub enum RequestError {
    NotJson,
    Malformed(&'static str),
}

fn parse_request(format: &RequestFormat, body: &[u8]) -> Result<Value, RequestError> {
    let text = std::str::from_utf8(body).map_err(|_| RequestError::NotJson)?;
    let request = json::parse(text).map_err(|_| RequestError::NotJson)?;
    if !matches!(request, Value::Object(_)) {
        return Err(RequestError::Malformed("the body must be a JSON object"));
    }
    (format.check)(&request).map_err(RequestError::Malformed)?;
    Ok(request)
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

struct Texts<'scan> {
    leaves: &'scan [usize],
    origins: &'scan [TextOrigin],
    scanned: &'scan [ScannedText],
}

fn blocked_entities(inspection: &Inspection, scanned: &[ScannedText], attachments: &[String]) -> BTreeSet<String> {
    let hits = scanned.iter().flat_map(|text| text.hits.iter());
    let mut blocked: BTreeSet<String> = hits.filter(|hit| inspection.action_for(hit) == Action::Blocked).map(|hit| hit.entity.clone()).collect();
    if !attachments.is_empty() && inspection.rules.blocks_attachments(inspection.mode) {
        blocked.insert(ATTACHMENT_ENTITY.to_string());
    }
    blocked
}

fn findings_of(inspection: &Inspection, texts: &Texts, attachments: &[String], is_blocked: bool) -> Findings {
    let mut findings = Findings::new();
    for (origin, scanned_text) in texts.origins.iter().zip(texts.scanned) {
        for hit in &scanned_text.hits {
            let action = if is_blocked { Action::Blocked } else { inspection.action_for(hit) };
            findings::add(&mut findings, finding_key(&inspection.caller, &origin.field, &hit.entity, &hit.detector, action), &Trace::NONE, 1, hit.score);
        }
    }
    let attachment_action = if is_blocked { Action::Blocked } else { Action::Flagged };
    for field in attachments {
        findings::add(&mut findings, finding_key(&inspection.caller, field, ATTACHMENT_ENTITY, ATTACHMENT_DETECTOR, attachment_action), &Trace::NONE, 1, 1.0);
    }
    findings
}

fn with_stand_ins(inspection: &Inspection, request: &Value, leaves: &[Leaf], texts: &Texts, stand_ins: &mut StandIns) -> Option<Value> {
    let mut pieces: Vec<Vec<(usize, usize, Vec<u8>)>> = vec![Vec::new(); leaves.len()];
    for (&leaf, scanned_text) in texts.leaves.iter().zip(texts.scanned) {
        let replaced: Vec<&Hit> = scanned_text.hits.iter().filter(|hit| inspection.action_for(hit) == Action::Redacted).collect();
        let form = if fields::is_identifier(inspection.format, &leaves[leaf]) { TagForm::Bare } else { TagForm::Bracketed };
        pieces[leaf] = replacements(&leaves[leaf].text, scanned_text, &replaced, stand_ins, form);
    }
    let is_changed = pieces.iter().any(|pieces| !pieces.is_empty());
    is_changed.then(|| request_texts::rewrite(request, &pieces))
}

pub fn redact_request<'body>(body: &'body [u8], inspection: &Inspection) -> Result<PromptRedaction<'body>, RequestError> {
    let format = inspection.format;
    let request = parse_request(format, body)?;
    let streams = request.get(format.stream_member).and_then(Value::as_bool).unwrap_or(false);
    let attachments = fields::attachments(format, &request);
    let leaves = request_texts::leaves_of(&request);
    let scanned_leaves = request_texts::to_scan(&leaves, &fields::exempt_paths(format, &attachments), &fields::harmless_words(format, &request));
    let texts: Vec<String> = scanned_leaves.iter().map(|&leaf| leaves[leaf].text.clone()).collect();
    let origins: Vec<TextOrigin> =
        scanned_leaves.iter().map(|&leaf| TextOrigin { service: inspection.caller.app.to_string(), field: fields::finding_field(format, &request, &leaves[leaf]) }).collect();
    let (scanned, stats) = scan::analyze(inspection.policy, inspection.detector, &texts, &origins);
    let blocked = blocked_entities(inspection, &scanned, &attachments);
    let texts = Texts { leaves: &scanned_leaves, origins: &origins, scanned: &scanned };
    let findings = findings_of(inspection, &texts, &attachments, !blocked.is_empty());
    if !blocked.is_empty() {
        return Ok(PromptRedaction { body: Cow::Owned(Vec::new()), findings, stats, restoration: Restoration::default(), blocked: blocked.into_iter().collect(), streams });
    }
    let mut stand_ins = StandIns::new(inspection.key);
    let redacted = with_stand_ins(inspection, &request, &leaves, &texts, &mut stand_ins);
    let body = redacted.map_or(Cow::Borrowed(body), |redacted| Cow::Owned(json::to_string(&redacted).into_bytes()));
    Ok(PromptRedaction { body, findings, stats, restoration: Restoration::from_stand_ins(&stand_ins), blocked: Vec::new(), streams })
}

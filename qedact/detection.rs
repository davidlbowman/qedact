use std::sync::{Mutex, RwLock};

use engine::{Detector, Policy};
use otlp::Signal;
use redaction::{Mode, Redaction, RedactionError};

use crate::owners::{Owner, Owners};

pub struct Detection {
    policy_path: String,
    codeowners_path: Option<String>,
    models_folder: String,
    cache_size: usize,
    live: RwLock<Live>,
    policy_texts: Mutex<PolicyTexts>,
}

struct Live {
    policy: Policy,
    detector: Detector,
    owners: Owners,
}

struct PolicyTexts {
    applied: String,
    refused: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Reload {
    Unchanged,
    StillRefused,
    Applied { models_reloaded: bool },
    Refused(String),
}

fn needs_new_detector(current: &Policy, next: &Policy) -> bool {
    current.models != next.models || current.template_cache != next.template_cache || current.gate != next.gate
}

pub struct Sources<'a> {
    pub policy_path: &'a str,
    pub codeowners_path: Option<&'a str>,
    pub models_folder: &'a str,
    pub cache_size: usize,
}

const TEXTS_SEPARATOR: char = '\0';

struct ParsedPolicy {
    policy: Policy,
    owners: Owners,
}

fn read_texts(policy_path: &str, codeowners_path: Option<&str>) -> Result<String, String> {
    let read = |path: &str| std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"));
    let mut text = read(policy_path)?;
    if let Some(codeowners_path) = codeowners_path {
        text.push(TEXTS_SEPARATOR);
        text.push_str(&read(codeowners_path)?);
    }
    Ok(text)
}

fn parse_texts(policy_path: &str, texts: &str) -> Result<ParsedPolicy, String> {
    let (policy_text, codeowners_text) = texts.split_once(TEXTS_SEPARATOR).unwrap_or((texts, ""));
    let in_policy = |error: String| format!("{policy_path}: {error}");
    let policy = Policy::parse(policy_text).map_err(in_policy)?;
    let owners = Owners::from_policy(policy_text).map_err(in_policy)?.with_codeowners(codeowners_text);
    Ok(ParsedPolicy { policy, owners })
}

impl Detection {
    pub fn load(sources: Sources) -> Result<Detection, String> {
        let texts = read_texts(sources.policy_path, sources.codeowners_path)?;
        let ParsedPolicy { policy, owners } = parse_texts(sources.policy_path, &texts)?;
        let detector = Detector::new(&policy, sources.models_folder, sources.cache_size)?;
        Ok(Detection {
            policy_path: sources.policy_path.to_string(),
            codeowners_path: sources.codeowners_path.map(str::to_string),
            models_folder: sources.models_folder.to_string(),
            cache_size: sources.cache_size,
            live: RwLock::new(Live { policy, detector, owners }),
            policy_texts: Mutex::new(PolicyTexts { applied: texts, refused: None }),
        })
    }

    pub fn owner_of(&self, service: &str, code_location: &str) -> Option<Owner> {
        self.live.read().unwrap().owners.owner_of(service, code_location).cloned()
    }

    pub fn model_names(&self) -> Vec<String> {
        self.live.read().unwrap().detector.model_names()
    }

    pub fn redact(&self, signal: Signal, body: &[u8], mode: Mode) -> Result<Redaction, RedactionError> {
        let live = self.live.read().unwrap();
        redaction::redact_request(&live.policy, &live.detector, signal, body, mode)
    }

    pub fn reload_if_changed(&self) -> Reload {
        let mut texts = self.policy_texts.lock().unwrap();
        let text = match read_texts(&self.policy_path, self.codeowners_path.as_deref()) {
            Ok(text) => text,
            Err(error) => return Reload::Refused(error),
        };
        if text == texts.applied {
            texts.refused = None;
            return Reload::Unchanged;
        }
        if texts.refused.as_deref() == Some(text.as_str()) {
            return Reload::StillRefused;
        }
        match self.apply(&text) {
            Ok(models_reloaded) => {
                texts.applied = text;
                texts.refused = None;
                Reload::Applied { models_reloaded }
            }
            Err(error) => {
                texts.refused = Some(text);
                Reload::Refused(error)
            }
        }
    }

    fn apply(&self, text: &str) -> Result<bool, String> {
        let ParsedPolicy { policy, owners } = parse_texts(&self.policy_path, text)?;
        let models_change = needs_new_detector(&self.live.read().unwrap().policy, &policy);
        let new_detector = if models_change { Some(Detector::new(&policy, &self.models_folder, self.cache_size)?) } else { None };
        let mut live = self.live.write().unwrap();
        match new_detector {
            Some(detector) => live.detector = detector,
            None => live.detector.forget_answers(),
        }
        live.policy = policy;
        live.owners = owners;
        Ok(models_change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use otlp::Message;

    fn logs_request(line: &str) -> Vec<u8> {
        let mut body = Message::new();
        body.string(1, line);
        let mut record = Message::new();
        record.message(5, &body);
        let mut scope_logs = Message::new();
        scope_logs.message(2, &record);
        let mut resource_logs = Message::new();
        resource_logs.message(2, &scope_logs);
        let mut request = Message::new();
        request.message(1, &resource_logs);
        request.into_bytes()
    }

    fn scratch_policy(name: &str, text: &str) -> String {
        let path = format!("{}/{name}.toml", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()));
        std::fs::write(&path, text).unwrap();
        path
    }

    fn scratch_sources<'a>(policy_path: &'a str, codeowners_path: Option<&'a str>) -> Sources<'a> {
        Sources { policy_path, codeowners_path, models_folder: "/nowhere", cache_size: 100 }
    }

    #[test]
    fn reloads_owners_with_the_policy_and_when_codeowners_changes() {
        let policy_path = scratch_policy("owners", "[[owners.rules]]\nteam = 'labs'\nservices = ['lab-results']\n");
        let codeowners_path = scratch_policy("CODEOWNERS", "/billing/ @acme/billing\n");
        let detection = Detection::load(scratch_sources(&policy_path, Some(&codeowners_path))).unwrap();
        assert_eq!(detection.owner_of("lab-results", "").unwrap().team, "labs");
        assert_eq!(detection.owner_of("claims", "billing/eligibility.py:203").unwrap().team, "@acme/billing");
        std::fs::write(&codeowners_path, "/billing/ @acme/claims\n").unwrap();
        assert_eq!(detection.reload_if_changed(), Reload::Applied { models_reloaded: false });
        assert_eq!(detection.owner_of("claims", "billing/eligibility.py:203").unwrap().team, "@acme/claims");
        std::fs::write(&policy_path, "[[owners.rules]]\nteam = 'labs'\n").unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(_)));
        assert_eq!(detection.owner_of("lab-results", "").unwrap().team, "labs");
    }

    #[test]
    fn applies_a_changed_policy_and_keeps_the_last_good_one_when_the_next_is_broken() {
        let path = scratch_policy("reload", "");
        let detection = Detection::load(scratch_sources(&path, None)).unwrap();
        assert_eq!(detection.reload_if_changed(), Reload::Unchanged);
        let request = logs_request("mail ada.okafor@example.org about the results");
        let found = |detection: &Detection| detection.redact(Signal::Logs, &request, Mode::Flag).unwrap().findings.keys().map(|key| key.entity.clone()).collect::<Vec<_>>();
        assert!(found(&detection).contains(&"EMAIL_ADDRESS".to_string()));
        std::fs::write(&path, "[detect]\nignore_entities = ['EMAIL_ADDRESS']\n").unwrap();
        assert_eq!(detection.reload_if_changed(), Reload::Applied { models_reloaded: false });
        assert!(!found(&detection).contains(&"EMAIL_ADDRESS".to_string()));
        std::fs::write(&path, "[detect]\nnot_a_setting = 1\n").unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(_)));
        assert_eq!(detection.reload_if_changed(), Reload::StillRefused);
        assert!(!found(&detection).contains(&"EMAIL_ADDRESS".to_string()));
    }

    #[test]
    fn refuses_a_policy_whose_models_cannot_be_loaded() {
        let path = scratch_policy("models", "");
        let detection = Detection::load(scratch_sources(&path, None)).unwrap();
        std::fs::write(&path, "[[detect.models]]\nname = 'missing'\npath = 'missing'\n").unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(_)));
        assert!(detection.model_names().is_empty());
    }
}

use std::sync::{Mutex, RwLock};

use engine::{Detector, Policy};
use otlp::Signal;
use redaction::{Mode, Redaction, RedactionError};

pub struct Detection {
    policy_path: String,
    models_folder: String,
    cache_size: usize,
    live: RwLock<Live>,
    policy_texts: Mutex<PolicyTexts>,
}

struct Live {
    policy: Policy,
    detector: Detector,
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

impl Detection {
    pub fn load(policy_path: &str, models_folder: &str, cache_size: usize) -> Result<Detection, String> {
        let text = std::fs::read_to_string(policy_path).map_err(|error| format!("{policy_path}: {error}"))?;
        let policy = Policy::parse(&text).map_err(|error| format!("{policy_path}: {error}"))?;
        let detector = Detector::new(&policy, models_folder, cache_size)?;
        Ok(Detection {
            policy_path: policy_path.to_string(),
            models_folder: models_folder.to_string(),
            cache_size,
            live: RwLock::new(Live { policy, detector }),
            policy_texts: Mutex::new(PolicyTexts { applied: text, refused: None }),
        })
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
        let text = match std::fs::read_to_string(&self.policy_path) {
            Ok(text) => text,
            Err(error) => return Reload::Refused(format!("{}: {error}", self.policy_path)),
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
        let policy = Policy::parse(text).map_err(|error| format!("{}: {error}", self.policy_path))?;
        let models_change = needs_new_detector(&self.live.read().unwrap().policy, &policy);
        let new_detector = if models_change { Some(Detector::new(&policy, &self.models_folder, self.cache_size)?) } else { None };
        let mut live = self.live.write().unwrap();
        match new_detector {
            Some(detector) => live.detector = detector,
            None => live.detector.forget_answers(),
        }
        live.policy = policy;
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

    #[test]
    fn applies_a_changed_policy_and_keeps_the_last_good_one_when_the_next_is_broken() {
        let path = scratch_policy("reload", "");
        let detection = Detection::load(&path, "/nowhere", 100).unwrap();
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
        let detection = Detection::load(&path, "/nowhere", 100).unwrap();
        std::fs::write(&path, "[[detect.models]]\nname = 'missing'\npath = 'missing'\n").unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(_)));
        assert!(detection.model_names().is_empty());
    }
}

//! What qedact redacts, read from a TOML file. See `deploy/qedact.toml` for the defaults.

use std::collections::HashMap;

use regex::{Regex, RegexSet};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    keys: Keys,
    detect: Detect,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keys {
    redact: Vec<String>,
    skip: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Detect {
    language: String,
    score_threshold: f64,
    #[serde(default)]
    entity_thresholds: HashMap<String, f64>,
    #[serde(default)]
    ignore_entities: Vec<String>,
    #[serde(default)]
    min_length: usize,
    keys: DetectKeys,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DetectKeys {
    entities: Vec<String>,
}

pub struct Policy {
    redact_keys: RegexSet,
    skip_keys: RegexSet,
    pub language: String,
    pub score_threshold: f64,
    entity_thresholds: HashMap<String, f64>,
    ignore_entities: Vec<String>,
    key_entities: Vec<String>,
    pub min_length: usize,
}

impl Policy {
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
        let anchored = |patterns: &[String]| -> Result<RegexSet, String> {
            for p in patterns {
                Regex::new(p).map_err(|e| format!("key pattern {p:?}: {e}"))?;
            }
            RegexSet::new(patterns.iter().map(|p| format!("^(?:{p})$"))).map_err(|e| e.to_string())
        };
        Ok(Policy {
            redact_keys: anchored(&file.keys.redact)?,
            skip_keys: anchored(&file.keys.skip)?,
            language: file.detect.language,
            score_threshold: file.detect.score_threshold,
            entity_thresholds: file.detect.entity_thresholds,
            ignore_entities: file.detect.ignore_entities,
            key_entities: file.detect.keys.entities,
            min_length: file.detect.min_length,
        })
    }

    /// The value under this key is redacted whole, whatever it holds.
    pub fn redacts_key(&self, key: &str) -> bool {
        self.redact_keys.is_match(key)
    }

    /// The value under this key is left as it is: identity set by the deployment, not the app.
    pub fn skips_key(&self, key: &str) -> bool {
        self.skip_keys.is_match(key)
    }

    /// Whether a detection of this entity in an attribute key is redacted.
    pub fn accepts_in_key(&self, entity: &str) -> bool {
        self.key_entities.iter().any(|e| e == entity)
    }

    /// Whether a detection of this entity with this score is redacted.
    pub fn accepts(&self, entity: &str, score: f64) -> bool {
        !self.ignore_entities.iter().any(|e| e == entity)
            && score
                >= *self
                    .entity_thresholds
                    .get(entity)
                    .unwrap_or(&self.score_threshold)
    }
}

#[cfg(test)]
mod tests {
    use super::Policy;

    #[test]
    fn the_shipped_policy_parses_and_matches() {
        let policy = Policy::parse(include_str!("../../deploy/qedact.toml")).unwrap();
        for key in [
            "patient.mrn",
            "patient",
            "enduser.id",
            "client.address",
            "user.email",
            "http.request.header.authorization",
            "http.request.header.x-patient-id",
            "insurance.member_id",
            "dob",
            "user.home_address",
            "address",
        ] {
            assert!(policy.redacts_key(key), "{key} should be redacted");
        }
        for key in [
            "service.name",
            "http.route",
            "url.path",
            "db.query.text",
            "exception.message",
            "http.request.method",
            "db.system.name",
            "server.address",
            "gen_ai.usage.input_tokens",
        ] {
            assert!(
                !policy.redacts_key(key),
                "{key} should be scanned, not redacted"
            );
        }
        assert!(policy.skips_key("service.name"));
        assert!(!policy.skips_key("http.request.method"));
        assert!(!policy.accepts("URL", 0.5));
        assert!(policy.accepts("URL", 0.6));
        assert!(policy.accepts("PERSON", 0.5));
        assert!(!policy.accepts("ORGANIZATION", 1.0));
        assert!(policy.accepts_in_key("EMAIL_ADDRESS"));
        assert!(!policy.accepts_in_key("PERSON"));
    }
}

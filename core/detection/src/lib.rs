use std::sync::{Mutex, RwLock};

use engine::{Detector, Policy};
use findings::owners::{Owner, Owners};
use findings::prompt_rules::PromptRules;

pub struct Detection {
    policy_path: String,
    codeowners_path: Option<String>,
    models_folder: String,
    cache_size: usize,
    live: RwLock<Live>,
    files: Mutex<SeenFiles>,
}

struct Live {
    policy: Policy,
    detector: Detector,
    owners: Owners,
    prompt_rules: PromptRules,
}

#[derive(Clone, PartialEq)]
struct Files {
    policy_path: String,
    policy: String,
    codeowners: String,
    word_files: Vec<(String, Result<String, String>)>,
}

struct SeenFiles {
    applied: Files,
    refused: Option<Files>,
    unreadable: Option<String>,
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

struct ParsedPolicy {
    policy: Policy,
    owners: Owners,
    prompt_rules: PromptRules,
}

fn read_file(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))
}

fn beside(policy_path: &str, path: &str) -> String {
    match policy_path.rsplit_once('/') {
        Some((folder, _)) if !path.starts_with('/') => format!("{folder}/{path}"),
        _ => path.to_string(),
    }
}

impl Files {
    fn read(policy_path: &str, codeowners_path: Option<&str>) -> Result<Files, String> {
        let policy = read_file(policy_path)?;
        let codeowners = codeowners_path.map_or_else(|| Ok(String::new()), read_file)?;
        let word_files = engine::word_files(&policy)
            .into_iter()
            .map(|path| {
                let contents = read_file(&beside(policy_path, &path));
                (path, contents)
            })
            .collect();
        Ok(Files { policy_path: policy_path.to_string(), policy, codeowners, word_files })
    }

    fn word_file(&self, path: &str) -> Result<String, String> {
        match self.word_files.iter().find(|(known, _)| known == path) {
            Some((_, contents)) => contents.clone(),
            None => Err(format!("{path}: not read")),
        }
    }

    fn parse(&self) -> Result<ParsedPolicy, String> {
        let in_policy = |error: String| format!("{}: {error}", self.policy_path);
        let policy = Policy::parse_with_files(&self.policy, &|path| self.word_file(path)).map_err(in_policy)?;
        let owners = Owners::from_policy(&self.policy).map_err(in_policy)?.with_codeowners(&self.codeowners);
        let prompt_rules = PromptRules::from_policy(&self.policy).map_err(in_policy)?;
        Ok(ParsedPolicy { policy, owners, prompt_rules })
    }
}

pub fn read_policy(policy_path: &str) -> Result<Policy, String> {
    let ParsedPolicy { policy, .. } = Files::read(policy_path, None)?.parse()?;
    Ok(policy)
}

impl Detection {
    pub fn load(sources: Sources) -> Result<Detection, String> {
        let files = Files::read(sources.policy_path, sources.codeowners_path)?;
        let ParsedPolicy { policy, owners, prompt_rules } = files.parse()?;
        let detector = Detector::new(&policy, sources.models_folder, sources.cache_size)?;
        Ok(Detection {
            policy_path: sources.policy_path.to_string(),
            codeowners_path: sources.codeowners_path.map(str::to_string),
            models_folder: sources.models_folder.to_string(),
            cache_size: sources.cache_size,
            live: RwLock::new(Live { policy, detector, owners, prompt_rules }),
            files: Mutex::new(SeenFiles { applied: files, refused: None, unreadable: None }),
        })
    }

    pub fn owner_of(&self, service: &str, code_location: &str) -> Option<Owner> {
        self.live.read().unwrap().owners.owner_of(service, code_location).cloned()
    }

    pub fn model_names(&self) -> Vec<String> {
        self.live.read().unwrap().detector.model_names()
    }

    pub fn inspect<T>(&self, work: impl FnOnce(&Policy, &Detector) -> T) -> T {
        let live = self.live.read().unwrap();
        work(&live.policy, &live.detector)
    }

    pub fn inspect_prompts<T>(&self, work: impl FnOnce(&Policy, &Detector, &PromptRules) -> T) -> T {
        let live = self.live.read().unwrap();
        work(&live.policy, &live.detector, &live.prompt_rules)
    }

    pub fn reload_if_changed(&self) -> Reload {
        let mut seen = self.files.lock().unwrap();
        let files = match Files::read(&self.policy_path, self.codeowners_path.as_deref()) {
            Ok(files) => files,
            Err(error) if seen.unreadable.as_ref() == Some(&error) => return Reload::StillRefused,
            Err(error) => {
                seen.unreadable = Some(error.clone());
                return Reload::Refused(error);
            }
        };
        seen.unreadable = None;
        if files == seen.applied {
            seen.refused = None;
            return Reload::Unchanged;
        }
        if seen.refused.as_ref() == Some(&files) {
            return Reload::StillRefused;
        }
        match self.apply(&files) {
            Ok(models_reloaded) => {
                *seen = SeenFiles { applied: files, refused: None, unreadable: None };
                Reload::Applied { models_reloaded }
            }
            Err(error) => {
                seen.refused = Some(files);
                Reload::Refused(error)
            }
        }
    }

    fn apply(&self, files: &Files) -> Result<bool, String> {
        let ParsedPolicy { policy, owners, prompt_rules } = files.parse()?;
        let models_change = needs_new_detector(&self.live.read().unwrap().policy, &policy);
        let new_detector = if models_change { Some(Detector::new(&policy, &self.models_folder, self.cache_size)?) } else { None };
        let mut live = self.live.write().unwrap();
        match new_detector {
            Some(detector) => live.detector = detector,
            None => live.detector.forget_answers(),
        }
        live.policy = policy;
        live.owners = owners;
        live.prompt_rules = prompt_rules;
        Ok(models_change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_file(name: &str, text: &str) -> String {
        let path = format!("{}/{name}", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()));
        std::fs::write(&path, text).unwrap();
        path
    }

    fn scratch_policy(name: &str, text: &str) -> String {
        scratch_file(&format!("{name}.toml"), text)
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
        let texts = vec!["mail ada.okafor@example.org about the results".to_string()];
        let found = |detection: &Detection| detection.inspect(|policy, detector| detector.analyze(&texts, policy).0.concat().into_iter().map(|hit| hit.entity).collect::<Vec<_>>());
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
    fn a_defined_type_and_its_word_file_are_reloaded_and_a_failed_example_keeps_the_old_policy() {
        scratch_file("sites.txt", "Harbor House\n");
        let defined = |settings: &str| format!("[[detect.types]]\nname = 'SITE'\nwords_file = 'sites.txt'\n{settings}");
        let path = scratch_policy("types", &defined(""));
        let detection = Detection::load(scratch_sources(&path, None)).unwrap();
        let finds = |text: &str| {
            detection.inspect(|policy, detector| detector.analyze(&[text.to_string()], policy).0.concat().iter().any(|hit| hit.entity == "SITE"))
        };
        assert!(finds("at Harbor House") && !finds("at Elm Annex"));
        scratch_file("sites.txt", "Harbor House\nElm Annex\n");
        assert_eq!(detection.reload_if_changed(), Reload::Applied { models_reloaded: false });
        assert!(finds("at Elm Annex"));
        std::fs::write(&path, defined("must_match = ['Oak Hall']\n")).unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(reason) if reason.contains("SITE") && reason.contains("Oak Hall")));
        assert_eq!(detection.reload_if_changed(), Reload::StillRefused);
        assert!(finds("at Elm Annex"));
        scratch_file("sites.txt", "Harbor House\nOak Hall\n");
        assert_eq!(detection.reload_if_changed(), Reload::Applied { models_reloaded: false });
        assert!(finds("at Oak Hall") && !finds("at Elm Annex"));
    }

    #[test]
    fn refuses_an_unreadable_policy_once_until_the_failure_changes() {
        let path = scratch_policy("unreadable", "");
        let detection = Detection::load(scratch_sources(&path, None)).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(_)));
        assert_eq!(detection.reload_if_changed(), Reload::StillRefused);
        std::fs::write(&path, "").unwrap();
        assert_eq!(detection.reload_if_changed(), Reload::Unchanged);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(detection.reload_if_changed(), Reload::Refused(_)));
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

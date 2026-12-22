use json::Value;

use crate::owners::{refuse_unknown_keys, string_list};
use crate::{Action, Mode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AttachmentRule {
    Block,
    Pass,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptRules {
    pub block: Vec<String>,
    pub flag: Vec<String>,
    pub attachments: AttachmentRule,
}

impl Default for PromptRules {
    fn default() -> PromptRules {
        PromptRules { block: Vec::new(), flag: Vec::new(), attachments: AttachmentRule::Block }
    }
}

impl PromptRules {
    pub fn from_policy(policy_text: &str) -> Result<PromptRules, String> {
        let file = toml::parse(policy_text).map_err(|error| format!("line {}: {}", error.line, error.reason))?;
        let Some(table) = file.get("prompts") else { return Ok(PromptRules::default()) };
        refuse_unknown_keys(table, "[prompts]", &["block", "flag", "attachments"])?;
        let block = string_list(table.get("block"), "prompts.block")?;
        let flag = string_list(table.get("flag"), "prompts.flag")?;
        if let Some(both) = block.iter().find(|entity| flag.contains(entity)) {
            return Err(format!("prompts: {both} is in both block and flag"));
        }
        let attachments = match table.get("attachments").map(Value::as_str) {
            None | Some(Some("block")) => AttachmentRule::Block,
            Some(Some("pass")) => AttachmentRule::Pass,
            _ => return Err("prompts.attachments must be \"block\" or \"pass\"".to_string()),
        };
        Ok(PromptRules { block, flag, attachments })
    }

    pub fn action_for(&self, entity: &str, mode: Mode) -> Action {
        let listed = |entities: &[String]| entities.iter().any(|listed| listed == entity);
        if !mode.redacts() || listed(&self.flag) {
            Action::Flagged
        } else if listed(&self.block) {
            Action::Blocked
        } else {
            Action::Redacted
        }
    }

    pub fn blocks_attachments(&self, mode: Mode) -> bool {
        mode.redacts() && self.attachments == AttachmentRule::Block
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_by_default_and_blocks_or_flags_what_the_policy_lists() {
        let rules = PromptRules::from_policy("[prompts]\nblock = ['US_SSN']\nflag = ['DATE_TIME']\nattachments = 'pass'\n").unwrap();
        assert_eq!(rules.action_for("PERSON", Mode::Redact), Action::Redacted);
        assert_eq!(rules.action_for("US_SSN", Mode::Redact), Action::Blocked);
        assert_eq!(rules.action_for("DATE_TIME", Mode::Redact), Action::Flagged);
        assert_eq!(rules.action_for("US_SSN", Mode::Flag), Action::Flagged);
        assert!(!rules.blocks_attachments(Mode::Redact));
        let defaults = PromptRules::from_policy("").unwrap();
        assert!(defaults.blocks_attachments(Mode::Redact) && !defaults.blocks_attachments(Mode::Flag));
        assert!(PromptRules::from_policy("[prompts]\nblock = ['X']\nflag = ['X']\n").is_err());
        assert!(PromptRules::from_policy("[prompts]\nattachments = 'maybe'\n").is_err());
        assert!(PromptRules::from_policy("[prompts]\nredact = []\n").is_err());
    }
}

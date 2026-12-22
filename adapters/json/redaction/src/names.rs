use std::collections::HashMap;

use engine::{Hit, Policy, UNVERIFIED_ENTITY};
use prompt_redaction::scan::ScannedText;

const LONGEST_SHOWN: usize = 64;
const MOST_DIGITS_SHOWN: usize = 4;

struct Facts {
    is_sensitive: bool,
    is_keyed: bool,
    position: usize,
    hits: Vec<Hit>,
    renaming_hits: Vec<Hit>,
}

#[derive(Default)]
pub struct Names {
    facts: HashMap<String, Facts>,
    in_order: Vec<String>,
}

pub fn hits_that_rename(policy: &Policy, hits: &[Hit]) -> Vec<Hit> {
    hits.iter().filter(|hit| policy.accepts_in_key(&hit.entity)).cloned().collect()
}

fn is_in_the_name_itself(hit: &Hit) -> bool {
    hit.entity != UNVERIFIED_ENTITY && hit.detector != engine::SLOT_DETECTOR
}

fn is_plain(name: &str) -> bool {
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    name.len() <= LONGEST_SHOWN
        && name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name.bytes().all(is_word)
        && name.bytes().filter(u8::is_ascii_digit).count() <= MOST_DIGITS_SHOWN
}

impl Names {
    pub fn learn(&mut self, policy: &Policy, name: &str) -> (bool, bool) {
        if let Some(facts) = self.facts.get(name) {
            return (facts.is_sensitive, facts.is_keyed);
        }
        let facts = Facts {
            is_sensitive: policy.redacts_key(name),
            is_keyed: policy.keyed_value_entity(name).is_some(),
            position: self.in_order.len(),
            hits: Vec::new(),
            renaming_hits: Vec::new(),
        };
        let learned = (facts.is_sensitive, facts.is_keyed);
        self.facts.insert(name.to_string(), facts);
        self.in_order.push(name.to_string());
        learned
    }

    pub fn each(&self, mut visit: impl FnMut(&str)) {
        self.in_order.iter().for_each(|name| visit(name));
    }

    pub fn settle(&mut self, policy: &Policy, scanned: &[ScannedText]) {
        for facts in self.facts.values_mut() {
            if let Some(scanned) = scanned.get(facts.position) {
                facts.hits = scanned.hits.iter().filter(|hit| is_in_the_name_itself(hit)).cloned().collect();
                facts.renaming_hits = hits_that_rename(policy, &facts.hits);
            }
        }
    }

    pub fn renaming_hits(&self, name: &str) -> &[Hit] {
        self.facts.get(name).map_or(&[], |facts| facts.renaming_hits.as_slice())
    }

    pub fn any_renamed(&self) -> bool {
        self.facts.values().any(|facts| !facts.renaming_hits.is_empty())
    }

    pub fn hits(&self, name: &str) -> &[Hit] {
        self.facts.get(name).map_or(&[], |facts| facts.hits.as_slice())
    }

    pub fn is_shown(&self, name: &str) -> bool {
        is_plain(name) && self.hits(name).is_empty()
    }
}

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;

use crate::recency::median_stamp;

const LONGEST_TEMPLATED_TEXT: usize = 256;
const SAME_TEMPLATE_SIMILARITY: f64 = 0.5;
const MOST_CLUSTERS_PER_SHAPE: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub hash: u64,
    pub has_digit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub start: usize,
    pub end: usize,
    pub tokens: (usize, usize),
    pub value_hash: u64,
    pub has_digit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemplateMatch {
    pub signature: u64,
    pub gaps: Vec<Gap>,
    pub tokens: Vec<Token>,
    pub static_positions: Vec<bool>,
    pub observations: u64,
}

struct Cluster {
    positions: Vec<Option<u64>>,
    observations: u64,
    last_used: u64,
}

pub struct TemplateMiner {
    shapes: HashMap<u64, Vec<Cluster>>,
    cluster_count: usize,
    clock: u64,
    hasher: RandomState,
}

fn is_separator(character: char) -> bool {
    character.is_whitespace()
        || matches!(character, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';' | ':' | '=' | '"' | '\'' | '`' | '/' | '\\' | '|' | '?' | '&')
}

pub fn token_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut token_start: Option<usize> = None;
    for (i, character) in text.char_indices() {
        match (is_separator(character), token_start) {
            (false, None) => token_start = Some(i),
            (true, Some(start)) => {
                spans.push((start, i));
                token_start = None;
            }
            _ => {}
        }
    }
    if let Some(start) = token_start {
        spans.push((start, text.len()));
    }
    spans
}

fn similarity(positions: &[Option<u64>], tokens: &[Token]) -> f64 {
    let same = positions.iter().zip(tokens).filter(|(position, token)| !token.has_digit && **position == Some(token.hash)).count();
    same as f64 / tokens.len() as f64
}

fn variable_position(token: &Token) -> Option<u64> {
    if token.has_digit {
        None
    } else {
        Some(token.hash)
    }
}

impl TemplateMiner {
    pub fn new() -> TemplateMiner {
        TemplateMiner { shapes: HashMap::new(), cluster_count: 0, clock: 0, hasher: RandomState::new() }
    }

    pub fn tokens(&self, text: &str) -> Vec<Token> {
        token_spans(text)
            .into_iter()
            .map(|(start, end)| Token { start, end, hash: self.hasher.hash_one(&text[start..end]), has_digit: text[start..end].chars().any(|character| character.is_ascii_digit()) })
            .collect()
    }

    pub fn observe(&mut self, scope: &str, text: &str, max_templates: usize) -> Option<TemplateMatch> {
        if max_templates == 0 || text.len() > LONGEST_TEMPLATED_TEXT {
            return None;
        }
        let tokens = self.tokens(text);
        if tokens.is_empty() {
            return None;
        }
        self.clock += 1;
        let shape = self.hasher.hash_one((scope, tokens.len()));
        let clusters = self.shapes.entry(shape).or_default();
        let best = clusters
            .iter()
            .enumerate()
            .map(|(index, cluster)| (index, similarity(&cluster.positions, &tokens)))
            .filter(|&(_, score)| score >= SAME_TEMPLATE_SIMILARITY)
            .fold(None, |best: Option<(usize, f64)>, candidate| match best {
                Some((_, best_score)) if best_score >= candidate.1 => best,
                _ => Some(candidate),
            });
        let index = match best {
            Some((index, _)) => {
                let cluster = &mut clusters[index];
                for (position, token) in cluster.positions.iter_mut().zip(&tokens) {
                    if *position != variable_position(token) {
                        *position = None;
                    }
                }
                index
            }
            None => {
                if clusters.len() >= MOST_CLUSTERS_PER_SHAPE {
                    let least_recent = (0..clusters.len()).min_by_key(|&index| clusters[index].last_used).unwrap_or(0);
                    clusters.swap_remove(least_recent);
                    self.cluster_count -= 1;
                }
                clusters.push(Cluster { positions: tokens.iter().map(variable_position).collect(), observations: 0, last_used: 0 });
                self.cluster_count += 1;
                clusters.len() - 1
            }
        };
        let cluster = &mut clusters[index];
        cluster.observations += 1;
        cluster.last_used = self.clock;
        let found = self.describe(scope, text, tokens, &self.shapes[&shape][index]);
        if self.cluster_count > max_templates {
            self.forget_least_recent_half();
        }
        Some(found)
    }

    fn describe(&self, scope: &str, text: &str, tokens: Vec<Token>, cluster: &Cluster) -> TemplateMatch {
        let mut signature_parts: Vec<Option<u64>> = Vec::new();
        let mut gaps: Vec<Gap> = Vec::new();
        for (i, position) in cluster.positions.iter().enumerate() {
            match position {
                Some(hash) => signature_parts.push(Some(*hash)),
                None => {
                    let extends_gap = i > 0 && cluster.positions[i - 1].is_none();
                    if extends_gap {
                        let gap = gaps.last_mut().unwrap();
                        gap.end = tokens[i].end;
                        gap.tokens.1 = i + 1;
                    } else {
                        signature_parts.push(None);
                        gaps.push(Gap { start: tokens[i].start, end: tokens[i].end, tokens: (i, i + 1), value_hash: 0, has_digit: false });
                    }
                }
            }
        }
        for gap in &mut gaps {
            gap.value_hash = self.hasher.hash_one(&text[gap.start..gap.end]);
            gap.has_digit = tokens[gap.tokens.0..gap.tokens.1].iter().any(|token| token.has_digit);
        }
        TemplateMatch {
            signature: self.hasher.hash_one((scope, signature_parts)),
            gaps,
            static_positions: cluster.positions.iter().map(Option::is_some).collect(),
            tokens,
            observations: cluster.observations,
        }
    }

    fn forget_least_recent_half(&mut self) {
        let Some(median) = median_stamp(self.shapes.values().flatten().map(|cluster| cluster.last_used)) else { return };
        for clusters in self.shapes.values_mut() {
            clusters.retain(|cluster| cluster.last_used > median);
        }
        self.shapes.retain(|_, clusters| !clusters.is_empty());
        self.cluster_count = self.shapes.values().map(Vec::len).sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_tokens_at_spaces_and_punctuation_but_keeps_joined_words() {
        let text = "user=ada.okafor@example.org (MR121160) O'Brien Xu-Lin /home/jdoe";
        let tokens: Vec<&str> = token_spans(text).into_iter().map(|(start, end)| &text[start..end]).collect();
        assert_eq!(tokens, vec!["user", "ada.okafor@example.org", "MR121160", "O", "Brien", "Xu-Lin", "home", "jdoe"]);
    }

    #[test]
    fn lines_of_one_template_share_a_signature_whatever_the_length_of_their_slots() {
        let mut miner = TemplateMiner::new();
        miner.observe("", "patient Ada Okafor registered", 100);
        let latin = miner.observe("", "patient Bo Lindqvist registered", 100).unwrap();
        miner.observe("", "patient 王伟 registered", 100);
        let chinese = miner.observe("", "patient 刘洋 registered", 100).unwrap();
        assert_eq!(latin.signature, chinese.signature);
        assert_eq!(latin.gaps.len(), 1);
        let text = "patient 刘洋 registered";
        assert_eq!(&text[chinese.gaps[0].start..chinese.gaps[0].end], "刘洋");
        assert_eq!(latin.static_positions, vec![true, false, false, true]);
    }

    #[test]
    fn tokens_with_digits_are_slots_from_the_first_line() {
        let mut miner = TemplateMiner::new();
        let text = "viewed record H90303283 at noon";
        let found = miner.observe("", text, 100).unwrap();
        assert_eq!(found.gaps.len(), 1);
        assert_eq!(&text[found.gaps[0].start..found.gaps[0].end], "H90303283");
        assert!(found.gaps[0].has_digit);
    }

    #[test]
    fn scopes_keep_templates_apart_and_the_oldest_are_forgotten() {
        let mut miner = TemplateMiner::new();
        let in_labs = miner.observe("labs", "patient Ada registered", 4).unwrap();
        let in_billing = miner.observe("billing", "patient Ada registered", 4).unwrap();
        assert_ne!(in_labs.signature, in_billing.signature);
        for i in 0..10 {
            miner.observe("", &format!("template number {} {}", "word ".repeat(i), i), 4);
        }
        assert!(miner.cluster_count <= 4);
    }
}

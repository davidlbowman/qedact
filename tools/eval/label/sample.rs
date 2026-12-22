use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};

use random::SplitMix64;
use otlp_redaction::TextOrigin;

const NUMBER_MARK: &str = "#";
const TITLE_CASE_WORD_MARK: &str = "A";

#[derive(Clone, Debug, PartialEq)]
pub struct Sampled {
    pub text: String,
    pub origin: TextOrigin,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct GroupKey {
    service: String,
    field: String,
    shape: String,
}

struct Group {
    kept: Vec<Sampled>,
    offered: usize,
}

pub struct Sampler {
    per_group: usize,
    random: SplitMix64,
    distinct_texts_seen: HashSet<u64>,
    groups: BTreeMap<GroupKey, Group>,
}

fn is_title_case(word: &str) -> bool {
    let mut characters = word.chars();
    characters.next().is_some_and(char::is_uppercase) && characters.any(char::is_lowercase)
}

fn word_shape(word: &str) -> &str {
    if word.chars().any(|character| character.is_ascii_digit()) {
        NUMBER_MARK
    } else if is_title_case(word) {
        TITLE_CASE_WORD_MARK
    } else {
        word
    }
}

pub fn shape(text: &str) -> String {
    let mut shape = String::with_capacity(text.len());
    let mut word_start = None;
    for (at, character) in text.char_indices() {
        match (character.is_alphanumeric(), word_start) {
            (true, None) => word_start = Some(at),
            (false, Some(start)) => {
                shape.push_str(word_shape(&text[start..at]));
                shape.push(character);
                word_start = None;
            }
            (false, None) => shape.push(character),
            (true, Some(_)) => {}
        }
    }
    if let Some(start) = word_start {
        shape.push_str(word_shape(&text[start..]));
    }
    shape
}

fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Sampler {
    pub fn new(per_group: usize, seed: u64) -> Sampler {
        Sampler { per_group: per_group.max(1), random: SplitMix64::new(seed), distinct_texts_seen: HashSet::new(), groups: BTreeMap::new() }
    }

    pub fn distinct_texts(&self) -> usize {
        self.distinct_texts_seen.len()
    }

    pub fn groups(&self) -> usize {
        self.groups.len()
    }

    pub fn offer(&mut self, text: String, origin: TextOrigin) {
        if !self.distinct_texts_seen.insert(fingerprint(&text)) {
            return;
        }
        let key = GroupKey { service: origin.service.clone(), field: origin.field.clone(), shape: shape(&text) };
        let group = self.groups.entry(key).or_insert_with(|| Group { kept: Vec::new(), offered: 0 });
        group.offered += 1;
        let candidate = Sampled { text, origin };
        if group.kept.len() < self.per_group {
            group.kept.push(candidate);
        } else {
            let slot = self.random.below(group.offered as u64) as usize;
            if slot < self.per_group {
                group.kept[slot] = candidate;
            }
        }
    }

    pub fn take(mut self, max_texts: usize) -> Vec<Sampled> {
        let mut groups: Vec<(GroupKey, std::vec::IntoIter<Sampled>)> =
            std::mem::take(&mut self.groups).into_iter().map(|(key, group)| (key, group.kept.into_iter())).collect();
        for last in (1..groups.len()).rev() {
            let other = self.random.below(last as u64 + 1) as usize;
            groups.swap(last, other);
        }
        let mut taken: Vec<(GroupKey, Sampled)> = Vec::new();
        while taken.len() < max_texts {
            let before = taken.len();
            for (key, kept) in groups.iter_mut() {
                if taken.len() == max_texts {
                    break;
                }
                if let Some(sampled) = kept.next() {
                    taken.push((key.clone(), sampled));
                }
            }
            if taken.len() == before {
                break;
            }
        }
        taken.sort_by(|(key, sampled), (other_key, other)| key.cmp(other_key).then_with(|| sampled.text.cmp(&other.text)));
        taken.into_iter().map(|(_, sampled)| sampled).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(field: &str) -> TextOrigin {
        TextOrigin { service: "labs".to_string(), field: field.to_string() }
    }

    #[test]
    fn one_shape_covers_a_log_line_whatever_names_and_numbers_fill_it() {
        assert_eq!(shape("Results ready for Ada Okafor (MRN 48213977)"), shape("Results ready for Jo Lee (MRN 1)"));
        assert_eq!(shape("Results ready for Ada Okafor (MRN 48213977)"), "A ready for A A (MRN #)");
        assert_eq!(shape("GET /patients/{id}"), "GET /patients/{id}");
        assert_ne!(shape("results ready"), shape("results sent"));
    }

    #[test]
    fn keeps_at_most_the_group_size_of_each_shape_and_counts_each_text_once() {
        let mut sampler = Sampler::new(2, 7);
        for patient in ["Ada", "Bo", "Cy", "Di", "Ada"] {
            sampler.offer(format!("paged Dr {patient}"), origin("log.body"));
        }
        sampler.offer("cache warm".to_string(), origin("log.body"));
        sampler.offer("paged Dr Ada".to_string(), origin("span.name"));
        assert_eq!((sampler.distinct_texts(), sampler.groups()), (5, 2));
        let taken = sampler.take(100);
        assert_eq!(taken.len(), 3);
        assert_eq!(taken.iter().filter(|sampled| sampled.text.starts_with("paged")).count(), 2);
    }

    #[test]
    fn takes_one_of_each_group_before_a_second_of_any() {
        let mut sampler = Sampler::new(5, 1);
        for index in 0..5 {
            sampler.offer(format!("job {index} done"), origin("log.body"));
            sampler.offer(format!("user Ada{index} signed in"), origin("span.name"));
        }
        sampler.offer("cache warm".to_string(), origin("log.body"));
        let taken = sampler.take(3);
        let distinct_shapes: HashSet<String> = taken.iter().map(|sampled| shape(&sampled.text)).collect();
        assert_eq!(distinct_shapes.len(), 3);
    }
}

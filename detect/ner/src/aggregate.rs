//! From each token's label probabilities to entities, as Hugging Face's token-classification
//! pipeline does it with `aggregation_strategy` "simple" or "max".

use crate::Entity;

/// A token's place in the text, whether it continues the word before, and its probabilities.
pub struct Scored<'a> {
    pub start: usize,
    pub end: usize,
    pub continues: bool,
    pub probabilities: &'a [f32],
}

/// A token or word with its chosen label.
struct Labeled {
    start: usize,
    end: usize,
    label: usize,
    score: f32,
}

/// "simple": each token takes its likeliest label, then neighbours are grouped.
pub fn simple(tokens: &[Scored], labels: &[String]) -> Vec<Entity> {
    let labeled: Vec<Labeled> = tokens
        .iter()
        .map(|t| {
            let (label, score) = best(t.probabilities);
            Labeled { start: t.start, end: t.end, label, score }
        })
        .collect();
    group(&labeled, labels)
}

/// "max": the tokens of a word take the label of the one with the highest probability, then
/// neighbouring words are grouped.
pub fn max(tokens: &[Scored], labels: &[String]) -> Vec<Entity> {
    let mut words: Vec<Labeled> = Vec::new();
    let mut top = 0.0f32;
    for (i, t) in tokens.iter().enumerate() {
        let (label, score) = best(t.probabilities);
        match words.last_mut() {
            Some(word) if i > 0 && t.continues => {
                word.end = t.end;
                // The first of equal maxima wins, as Python's `max` has it.
                if score > top {
                    (word.label, word.score, top) = (label, score, score);
                }
            }
            _ => {
                words.push(Labeled { start: t.start, end: t.end, label, score });
                top = score;
            }
        }
    }
    group(&words, labels)
}

/// The likeliest label and its probability; the first of equal maxima wins, as in NumPy.
fn best(probabilities: &[f32]) -> (usize, f32) {
    let mut found = (0, f32::NEG_INFINITY);
    for (i, &p) in probabilities.iter().enumerate() {
        if p > found.1 {
            found = (i, p);
        }
    }
    found
}

/// A label's `B-` or `I-` prefix, and the entity group after it. A label without one is an `I`.
fn tag(label: &str) -> (bool, &str) {
    if let Some(group) = label.strip_prefix("B-") {
        (true, group)
    } else {
        (false, label.strip_prefix("I-").unwrap_or(label))
    }
}

/// Neighbours of one group merge, unless the later one begins with `B-`. A group's score is
/// its members' mean, and groups named "O" are dropped.
fn group(items: &[Labeled], labels: &[String]) -> Vec<Entity> {
    let mut entities = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let mut j = i + 1;
        while j < items.len() {
            let (begins, name) = tag(&labels[items[j].label]);
            if begins || name != tag(&labels[items[j - 1].label]).1 {
                break;
            }
            j += 1;
        }
        // The pipeline names a group after its first label, split at the first hyphen.
        let first = &labels[items[i].label];
        let name = first.split_once('-').map_or(first.as_str(), |(_, rest)| rest);
        if name != "O" {
            let mean = items[i..j].iter().map(|t| t.score as f64).sum::<f64>() / (j - i) as f64;
            entities.push(Entity { start: items[i].start, end: items[j - 1].end, label: name.to_string(), score: mean as f32 });
        }
        i = j;
    }
    entities
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn same(found: &[Entity], expected: &[(usize, usize, &str, f32)]) {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (e, &(start, end, label, score)) in found.iter().zip(expected) {
            assert_eq!((e.start, e.end, e.label.as_str()), (start, end, label));
            assert!((e.score - score).abs() < 1e-6, "{e:?}");
        }
    }

    #[test]
    fn simple_groups_tokens() {
        let names = labels(&["O", "B-PER", "I-PER", "B-LOC"]);
        let p = [[0.9, 0.05, 0.03, 0.02], [0.1, 0.8, 0.05, 0.05], [0.1, 0.2, 0.6, 0.1], [0.1, 0.7, 0.1, 0.1], [0.2, 0.1, 0.1, 0.6]];
        let spans = [(0, 3, false), (4, 7, false), (7, 9, true), (10, 13, false), (14, 18, false)];
        let tokens: Vec<Scored> = spans
            .iter()
            .zip(&p)
            .map(|(&(start, end, continues), probabilities)| Scored { start, end, continues, probabilities })
            .collect();
        same(&simple(&tokens, &names), &[(4, 9, "PER", 0.7), (10, 13, "PER", 0.7), (14, 18, "LOC", 0.6)]);
    }

    #[test]
    fn max_agrees_within_words() {
        let names = labels(&["O", "PATIENT", "ID"]);
        let p = [[0.2, 0.7, 0.1], [0.05, 0.05, 0.9], [0.1, 0.8, 0.1], [0.9, 0.05, 0.05], [0.1, 0.1, 0.8]];
        let spans = [(0, 3, false), (3, 5, true), (6, 9, false), (10, 11, false), (12, 14, false)];
        let tokens: Vec<Scored> = spans
            .iter()
            .zip(&p)
            .map(|(&(start, end, continues), probabilities)| Scored { start, end, continues, probabilities })
            .collect();
        // The first word is an ID by its second token; "ID" then "PATIENT" don't merge.
        same(&max(&tokens, &names), &[(0, 5, "ID", 0.9), (6, 9, "PATIENT", 0.8), (12, 14, "ID", 0.8)]);
    }
}

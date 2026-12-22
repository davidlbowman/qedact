use crate::Entity;

const OUTSIDE: &str = "O";
const SCORE_OF_A_REPORTED_WORD: f32 = 0.5;

pub struct Scored<'a> {
    pub start: usize,
    pub end: usize,
    pub continues_word: bool,
    pub probabilities: &'a [f32],
}

struct Labeled {
    start: usize,
    end: usize,
    label: usize,
    score: f32,
}

pub fn simple(tokens: &[Scored], labels: &[String]) -> Vec<Entity> {
    let labeled: Vec<Labeled> = tokens
        .iter()
        .map(|token| {
            let (label, score) = likeliest_label(token.probabilities);
            Labeled { start: token.start, end: token.end, label, score }
        })
        .collect();
    group_neighbours(&labeled, labels)
}

pub fn max(tokens: &[Scored], labels: &[String]) -> Vec<Entity> {
    let mut words: Vec<Labeled> = Vec::new();
    let mut word_top_score = 0.0f32;
    for (i, token) in tokens.iter().enumerate() {
        let (label, score) = likeliest_label(token.probabilities);
        match words.last_mut() {
            Some(word) if i > 0 && token.continues_word => {
                word.end = token.end;
                if score > word_top_score {
                    (word.label, word.score, word_top_score) = (label, score, score);
                }
            }
            _ => {
                words.push(Labeled { start: token.start, end: token.end, label, score });
                word_top_score = score;
            }
        }
    }
    group_neighbours(&words, labels)
}

pub fn words_above(least_probability: f32, tokens: &[Scored], labels: &[String]) -> Vec<Entity> {
    let mut words = Vec::new();
    let mut first = 0;
    while first < tokens.len() {
        let continuing = tokens[first + 1..].iter().take_while(|token| token.continues_word).count();
        let word = &tokens[first..first + 1 + continuing];
        words.push(label_whole_word(word, least_probability, labels));
        first += word.len();
    }
    group_neighbours(&words, labels)
}

fn label_whole_word(word: &[Scored], least_probability: f32, labels: &[String]) -> Labeled {
    let group_of = |label: usize| split_bio_tag(&labels[label]).1;
    let mean_of_group = |group: &str| {
        let total: f32 = word
            .iter()
            .flat_map(|token| token.probabilities.iter().enumerate())
            .filter(|(label, _)| group_of(*label) == group)
            .map(|(_, probability)| probability)
            .sum();
        total / word.len() as f32
    };
    let opening = word[0].probabilities;
    let mut best = (0, f32::NEG_INFINITY);
    for label in (0..labels.len()).filter(|&label| group_of(label) != OUTSIDE) {
        let mean = mean_of_group(group_of(label));
        let opens_likelier = mean == best.1 && group_of(label) == group_of(best.0) && opening[label] > opening[best.0];
        if mean > best.1 || opens_likelier {
            best = (label, mean);
        }
    }
    let (label, score) = if best.1 >= least_probability {
        (best.0, best.1.max(SCORE_OF_A_REPORTED_WORD))
    } else {
        (labels.iter().position(|label| label == OUTSIDE).unwrap_or(0), 1.0 - best.1)
    };
    Labeled { start: word[0].start, end: word[word.len() - 1].end, label, score }
}

fn likeliest_label(probabilities: &[f32]) -> (usize, f32) {
    let mut likeliest = (0, f32::NEG_INFINITY);
    for (label, &probability) in probabilities.iter().enumerate() {
        if probability > likeliest.1 {
            likeliest = (label, probability);
        }
    }
    likeliest
}

fn split_bio_tag(label: &str) -> (bool, &str) {
    match label.strip_prefix("B-") {
        Some(group) => (true, group),
        None => (false, label.strip_prefix("I-").unwrap_or(label)),
    }
}

fn pipeline_group_name(label: &str) -> &str {
    label.split_once('-').map_or(label, |(_, group)| group)
}

fn group_neighbours(items: &[Labeled], labels: &[String]) -> Vec<Entity> {
    let mut entities = Vec::new();
    let mut first = 0;
    while first < items.len() {
        let mut end = first + 1;
        while end < items.len() {
            let (begins, group) = split_bio_tag(&labels[items[end].label]);
            if begins || group != split_bio_tag(&labels[items[end - 1].label]).1 {
                break;
            }
            end += 1;
        }
        let group = pipeline_group_name(&labels[items[first].label]);
        if group != OUTSIDE {
            let mean = items[first..end].iter().map(|item| item.score as f64).sum::<f64>() / (end - first) as f64;
            entities.push(Entity { start: items[first].start, end: items[end - 1].end, label: group.to_string(), score: mean as f32 });
        }
        first = end;
    }
    entities
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn scored<'a>(spans: &[(usize, usize, bool)], probabilities: &'a [[f32; 4]]) -> Vec<Scored<'a>> {
        spans
            .iter()
            .zip(probabilities)
            .map(|(&(start, end, continues_word), probabilities)| Scored { start, end, continues_word, probabilities })
            .collect()
    }

    fn assert_entities(found: &[Entity], expected: &[(usize, usize, &str, f32)]) {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (entity, &(start, end, label, score)) in found.iter().zip(expected) {
            assert_eq!((entity.start, entity.end, entity.label.as_str()), (start, end, label));
            assert!((entity.score - score).abs() < 1e-6, "{entity:?}");
        }
    }

    #[test]
    fn simple_groups_neighbouring_tokens_until_a_b_prefix() {
        let names = labels(&["O", "B-PER", "I-PER", "B-LOC"]);
        let probabilities = [[0.9, 0.05, 0.03, 0.02], [0.1, 0.8, 0.05, 0.05], [0.1, 0.2, 0.6, 0.1], [0.1, 0.7, 0.1, 0.1], [0.2, 0.1, 0.1, 0.6]];
        let tokens = scored(&[(0, 3, false), (4, 7, false), (7, 9, true), (10, 13, false), (14, 18, false)], &probabilities);
        assert_entities(&simple(&tokens, &names), &[(4, 9, "PER", 0.7), (10, 13, "PER", 0.7), (14, 18, "LOC", 0.6)]);
    }

    #[test]
    fn max_labels_each_word_by_its_likeliest_token() {
        let names = labels(&["O", "PATIENT", "ID", "UNUSED"]);
        let probabilities = [[0.2, 0.7, 0.1, 0.0], [0.05, 0.05, 0.9, 0.0], [0.1, 0.8, 0.1, 0.0], [0.9, 0.05, 0.05, 0.0], [0.1, 0.1, 0.8, 0.0]];
        let tokens = scored(&[(0, 3, false), (3, 5, true), (6, 9, false), (10, 11, false), (12, 14, false)], &probabilities);
        assert_entities(&max(&tokens, &names), &[(0, 5, "ID", 0.9), (6, 9, "PATIENT", 0.8), (12, 14, "ID", 0.8)]);
    }

    #[test]
    fn words_above_reports_whole_words_by_their_pieces_mean() {
        let names = labels(&["O", "B-PER", "I-PER", "B-LOC"]);
        let probabilities = [[0.9, 0.05, 0.05, 0.0], [0.4, 0.1, 0.5, 0.0], [0.1, 0.8, 0.1, 0.0], [0.6, 0.1, 0.3, 0.0], [0.1, 0.1, 0.8, 0.0], [0.1, 0.8, 0.1, 0.0]];
        let tokens = scored(&[(0, 2, false), (2, 5, true), (6, 9, false), (9, 12, true), (13, 16, false), (17, 20, false)], &probabilities);
        assert_entities(&words_above(0.5, &tokens, &names), &[(6, 16, "PER", 0.775), (17, 20, "PER", 0.9)]);
        assert_entities(&words_above(0.3, &tokens, &names)[..1], &[(0, 5, "PER", 0.5)]);
    }
}

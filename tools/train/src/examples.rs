use crate::network::{Sequence, IGNORED_LABEL};
use ner::Tokenizer;

const OUTSIDE_LABEL: &str = "O";
const SPECIAL_TOKENS: usize = 2;

pub const STANFORD_LABELS_BY_ENTITY: &[(&str, &str)] = &[
    ("PERSON", "PATIENT"),
    ("DATE_TIME", "DATE"),
    ("LOCATION", "HOSPITAL"),
    ("ORGANIZATION", "VENDOR"),
    ("PHONE_NUMBER", "PHONE"),
    ("MEDICAL_RECORD_NUMBER", "ID"),
    ("US_HEALTH_INSURANCE_MEMBER_ID", "ID"),
    ("US_CLAIM_NUMBER", "ID"),
    ("US_PRESCRIPTION_NUMBER", "ID"),
    ("US_REFERRAL_NUMBER", "ID"),
    ("US_DRIVER_LICENSE", "ID"),
    ("US_SSN", "ID"),
];

pub struct LabeledSpan {
    pub start: usize,
    pub end: usize,
    pub entity: String,
}

pub struct Example {
    pub text: String,
    pub spans: Vec<LabeledSpan>,
}

pub fn parse_example(line: &str) -> Result<Example, String> {
    let value = json::parse(line).map_err(|error| format!("byte {}: {}", error.at, error.reason))?;
    let text = value.get("text").and_then(json::Value::as_str).ok_or("no text")?.to_string();
    let mut spans = Vec::new();
    for span in value.get("spans").and_then(json::Value::as_array).ok_or("no spans")? {
        let offset = |key: &str| span.get(key).and_then(json::Value::as_u64).map(|offset| offset as usize).ok_or(format!("a span has no {key}"));
        let (start, end) = (offset("start")?, offset("end")?);
        if start >= end || end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(format!("span {start}..{end} isn't inside the text"));
        }
        let entity = span.get("entity").and_then(json::Value::as_str).ok_or("a span has no entity")?.to_string();
        spans.push(LabeledSpan { start, end, entity });
    }
    Ok(Example { text, spans })
}

struct EntityLabels {
    entity: String,
    beginning: usize,
    inside: usize,
}

pub struct Labeler {
    labels_by_entity: Vec<EntityLabels>,
    outside: usize,
}

impl Labeler {
    pub fn new(labels: &[String], labels_by_entity: &[(String, String)]) -> Result<Labeler, String> {
        let find = |label: &str| labels.iter().position(|known| known == label);
        let index_of = |label: &str| find(label).ok_or(format!("the model has no label {label}"));
        let mut entity_labels = Vec::new();
        for (entity, label) in labels_by_entity {
            let (beginning, inside) = match (find(&format!("B-{label}")), find(&format!("I-{label}"))) {
                (Some(beginning), Some(inside)) => (beginning, inside),
                _ => {
                    let index = index_of(label)?;
                    (index, index)
                }
            };
            entity_labels.push(EntityLabels { entity: entity.clone(), beginning, inside });
        }
        Ok(Labeler { labels_by_entity: entity_labels, outside: index_of(OUTSIDE_LABEL)? })
    }

    pub fn sequence(&self, tokenizer: &Tokenizer, example: &Example, max_positions: usize) -> Sequence {
        let pieces = tokenizer.tokenize(&example.text);
        let kept = pieces.len().min(max_positions - SPECIAL_TOKENS);
        let mut ids = Vec::with_capacity(kept + SPECIAL_TOKENS);
        let mut labels = Vec::with_capacity(kept + SPECIAL_TOKENS);
        ids.push(tokenizer.cls);
        labels.push(IGNORED_LABEL);
        let mut previous_span = None;
        for piece in &pieces[..kept] {
            ids.push(piece.id);
            let span = example.spans.iter().position(|span| span.start < piece.end && piece.start < span.end);
            labels.push(self.piece_label(example, span, previous_span));
            previous_span = span;
        }
        ids.push(tokenizer.sep);
        labels.push(IGNORED_LABEL);
        Sequence { ids, labels }
    }

    fn piece_label(&self, example: &Example, span: Option<usize>, previous_span: Option<usize>) -> i32 {
        let Some(span_index) = span else {
            return self.outside as i32;
        };
        let entity = &example.spans[span_index].entity;
        match self.labels_by_entity.iter().find(|labels| labels.entity == *entity) {
            Some(labels) if previous_span == span => labels.inside as i32,
            Some(labels) => labels.beginning as i32,
            None => IGNORED_LABEL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_corpus_lines_and_refuses_spans_outside_the_text() {
        let example = parse_example(r#"{"id":"x","text":"seen Ann Lee","spans":[{"start":5,"end":12,"entity":"PERSON"}]}"#).unwrap();
        assert_eq!((example.text.as_str(), example.spans[0].start, example.spans[0].end, example.spans[0].entity.as_str()), ("seen Ann Lee", 5, 12, "PERSON"));
        assert!(parse_example(r#"{"text":"short","spans":[{"start":2,"end":9,"entity":"PERSON"}]}"#).is_err());
    }

    #[test]
    fn labels_pieces_by_their_span_and_ignores_unmapped_entities() {
        let vocabulary = "[PAD]\n[UNK]\n[CLS]\n[SEP]\nseen\nann\nlee\nat\nx\n@\n.\ncom\n";
        let tokenizer = Tokenizer::new(vocabulary).unwrap();
        let labels = vec!["O".to_string(), "PATIENT".to_string()];
        let labeler = Labeler::new(&labels, &[("PERSON".to_string(), "PATIENT".to_string())]).unwrap();
        let example = parse_example(r#"{"text":"seen ann lee at x@x.com","spans":[{"start":5,"end":12,"entity":"PERSON"},{"start":16,"end":23,"entity":"EMAIL_ADDRESS"}]}"#).unwrap();
        let sequence = labeler.sequence(&tokenizer, &example, 512);
        assert_eq!(sequence.ids, vec![2, 4, 5, 6, 7, 8, 9, 8, 10, 11, 3]);
        assert_eq!(sequence.labels, vec![-1, 0, 1, 1, 0, -1, -1, -1, -1, -1, -1]);
        assert!(Labeler::new(&labels, &[("PERSON".to_string(), "HCW".to_string())]).is_err());
    }

    #[test]
    fn labels_a_span_begin_then_inside_when_the_model_uses_bio_tags() {
        let vocabulary = "[PAD]\n[UNK]\n[CLS]\n[SEP]\nseen\nann\nlee\nand\nbo\n";
        let tokenizer = Tokenizer::new(vocabulary).unwrap();
        let labels: Vec<String> = ["O", "B-PER", "I-PER"].iter().map(|label| label.to_string()).collect();
        let labeler = Labeler::new(&labels, &[("PERSON".to_string(), "PER".to_string())]).unwrap();
        let example = parse_example(r#"{"text":"seen ann lee and bo","spans":[{"start":5,"end":12,"entity":"PERSON"},{"start":17,"end":19,"entity":"PERSON"}]}"#).unwrap();
        assert_eq!(labeler.sequence(&tokenizer, &example, 512).labels, vec![-1, 0, 1, 2, 0, 1, -1]);
    }
}

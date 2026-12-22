use std::collections::BTreeMap;

use engine::Hit;

use crate::item::Item;
use crate::labeled_text::Span;

pub fn counts_toward_coverage(character: char) -> bool {
    character.is_alphanumeric()
}

fn overlaps(hit: &Hit, span: &Span) -> bool {
    span.overlaps(hit.start, hit.end)
}

pub fn coverage(text: &str, span: &Span, hits: &[Hit]) -> (usize, usize) {
    let (mut covered, mut total) = (0, 0);
    let end = span.end.min(text.len());
    for (offset, character) in text[span.start.min(end)..end].char_indices() {
        if !counts_toward_coverage(character) {
            continue;
        }
        let at = span.start + offset;
        total += character.len_utf8();
        if hits.iter().any(|hit| hit.start <= at && at < hit.end) {
            covered += character.len_utf8();
        }
    }
    (covered, total)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Covered,
    Partial,
    Missed,
}

impl Outcome {
    pub fn of(covered: usize, total: usize) -> Outcome {
        if covered >= total {
            Outcome::Covered
        } else if covered == 0 {
            Outcome::Missed
        } else {
            Outcome::Partial
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Outcome::Covered => "covered",
            Outcome::Partial => "partial",
            Outcome::Missed => "missed",
        }
    }
}

pub fn dominant_entity(span: &Span, hits: &[Hit]) -> Option<String> {
    let mut best: Option<(usize, &Hit)> = None;
    for hit in hits {
        if !overlaps(hit, span) {
            continue;
        }
        let overlap = hit.end.min(span.end) - hit.start.max(span.start);
        if best.map_or(true, |(best_overlap, _)| overlap > best_overlap) {
            best = Some((overlap, hit));
        }
    }
    best.map(|(_, hit)| hit.entity.clone())
}

pub fn false_alarms<'a>(spans: &[Span], hits: &'a [Hit]) -> Vec<&'a Hit> {
    hits.iter().filter(|hit| !spans.iter().any(|span| overlaps(hit, span))).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub values: usize,
    pub covered: usize,
    pub partial: usize,
    pub missed: usize,
    pub bytes: usize,
    pub bytes_covered: usize,
    pub typed: usize,
    pub typed_right: usize,
}

fn ratio(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f64 / denominator as f64
    }
}

pub fn per_thousand(count: usize, texts: usize) -> f64 {
    ratio(count * 1000, texts)
}

impl Counts {
    pub fn leak_rate(&self) -> f64 {
        ratio(self.partial + self.missed, self.values)
    }

    pub fn missed_rate(&self) -> f64 {
        ratio(self.missed, self.values)
    }

    pub fn partial_rate(&self) -> f64 {
        ratio(self.partial, self.values)
    }

    pub fn character_recall(&self) -> f64 {
        ratio(self.bytes_covered, self.bytes)
    }

    pub fn type_accuracy(&self) -> f64 {
        ratio(self.typed_right, self.typed)
    }

    fn add(&mut self, outcome: Outcome, covered: usize, total: usize, typed_right: Option<bool>) {
        self.values += 1;
        match outcome {
            Outcome::Covered => self.covered += 1,
            Outcome::Partial => self.partial += 1,
            Outcome::Missed => self.missed += 1,
        }
        self.bytes += total;
        self.bytes_covered += covered;
        if let Some(right) = typed_right {
            self.typed += 1;
            if right {
                self.typed_right += 1;
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Miss {
    pub item: usize,
    pub span: usize,
    pub outcome: Outcome,
}

#[derive(Clone, Debug)]
pub struct Alarm {
    pub item: usize,
    pub hit: Hit,
}

#[derive(Default)]
pub struct Score {
    pub texts: usize,
    pub negatives: usize,
    pub overall: Counts,
    pub by_entity: BTreeMap<String, Counts>,
    pub by_category: BTreeMap<String, Counts>,
    pub by_name_origin: BTreeMap<String, Counts>,
    pub category_texts: BTreeMap<String, usize>,
    pub alarms_by_entity: BTreeMap<String, usize>,
    pub alarms_by_category: BTreeMap<String, usize>,
    pub alarm_count: usize,
    pub negatives_hit: usize,
    pub negatives_hit_not_date: usize,
    pub negatives_hit_by_entity: BTreeMap<String, usize>,
    pub confusion: BTreeMap<(String, String), usize>,
    pub misses: Vec<Miss>,
    pub alarms: Vec<Alarm>,
}

impl Score {
    pub fn add(&mut self, index: usize, item: &Item, hits: &[Hit]) {
        self.texts += 1;
        *self.category_texts.entry(item.category.clone()).or_insert(0) += 1;
        let mut required = 0;
        for (span_index, span) in item.spans.iter().enumerate() {
            if span.optional {
                continue;
            }
            required += 1;
            let (covered, total) = coverage(&item.text, span, hits);
            let outcome = Outcome::of(covered, total);
            let typed_right = if outcome == Outcome::Covered {
                let entity = dominant_entity(span, hits).unwrap_or_default();
                let right = entity == span.entity;
                if !right {
                    *self.confusion.entry((span.entity.clone(), entity)).or_insert(0) += 1;
                }
                Some(right)
            } else {
                self.misses.push(Miss { item: index, span: span_index, outcome });
                None
            };
            self.overall.add(outcome, covered, total, typed_right);
            self.by_entity.entry(span.entity.clone()).or_default().add(outcome, covered, total, typed_right);
            self.by_category.entry(item.category.clone()).or_default().add(outcome, covered, total, typed_right);
            if !span.name_origin.is_empty() {
                self.by_name_origin.entry(span.name_origin.clone()).or_default().add(outcome, covered, total, typed_right);
            }
        }
        let alarms = false_alarms(&item.spans, hits);
        self.alarm_count += alarms.len();
        *self.alarms_by_category.entry(item.category.clone()).or_insert(0) += alarms.len();
        for hit in &alarms {
            *self.alarms_by_entity.entry(hit.entity.clone()).or_insert(0) += 1;
            self.alarms.push(Alarm { item: index, hit: (*hit).clone() });
        }
        if required == 0 {
            self.negatives += 1;
            if !alarms.is_empty() {
                self.negatives_hit += 1;
            }
            if alarms.iter().any(|hit| hit.entity != "DATE_TIME") {
                self.negatives_hit_not_date += 1;
            }
            let mut entities: Vec<&str> = alarms.iter().map(|hit| hit.entity.as_str()).collect();
            entities.sort();
            entities.dedup();
            for entity in entities {
                *self.negatives_hit_by_entity.entry(entity.to_string()).or_insert(0) += 1;
            }
        }
    }

    pub fn per_thousand_texts(&self, count: usize) -> f64 {
        per_thousand(count, self.texts)
    }

    pub fn category(&self, name: &str) -> (Counts, usize) {
        (self.by_category.get(name).cloned().unwrap_or_default(), self.alarms_by_category.get(name).copied().unwrap_or(0))
    }

    pub fn date_alarm_count(&self) -> usize {
        self.alarms_by_entity.get("DATE_TIME").copied().unwrap_or(0)
    }

    pub fn share_of_negatives(&self, count: usize) -> f64 {
        ratio(count, self.negatives)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(start: usize, end: usize, entity: &str) -> Hit {
        Hit { start, end, entity: entity.to_string(), score: 0.9, detector: "test".to_string() }
    }

    fn item(text: &str, spans: Vec<Span>) -> Item {
        Item { id: "t".to_string(), category: "c".to_string(), text: text.to_string(), spans, field: String::new(), reviewed: true }
    }

    #[test]
    fn a_value_inside_a_hit_is_covered() {
        let text = "pt Jane Roe c/o chest pain";
        let value = Span::new(3, 11, "PERSON");
        assert_eq!(coverage(text, &value, &[hit(0, 11, "PERSON")]), (7, 7));
        assert_eq!(Outcome::of(7, 7), Outcome::Covered);
    }

    #[test]
    fn punctuation_between_hits_does_not_count() {
        let text = "seen Smith, John today";
        let value = Span::new(5, 16, "PERSON");
        let (covered, total) = coverage(text, &value, &[hit(5, 10, "PERSON"), hit(12, 16, "PERSON")]);
        assert_eq!((covered, total), (9, 9));
        assert_eq!(Outcome::of(covered, total), Outcome::Covered);
    }

    #[test]
    fn a_value_half_covered_is_partial_and_leaks() {
        let text = "to maria.gonzalez@example.org";
        let value = Span::new(3, 29, "EMAIL_ADDRESS");
        let (covered, total) = coverage(text, &value, &[hit(3, 8, "PERSON")]);
        assert_eq!(covered, 5);
        assert_eq!(Outcome::of(covered, total), Outcome::Partial);
        let mut score = Score::default();
        score.add(0, &item(text, vec![value]), &[hit(3, 8, "PERSON")]);
        assert_eq!(score.overall.partial, 1);
        assert_eq!(score.overall.leak_rate(), 1.0);
        assert_eq!(score.alarm_count, 0);
    }

    #[test]
    fn a_value_no_hit_touches_is_missed() {
        let text = "MRN 00482913 ok";
        let value = Span::new(4, 12, "MEDICAL_RECORD_NUMBER");
        assert_eq!(Outcome::of(coverage(text, &value, &[hit(13, 15, "PERSON")]).0, 8), Outcome::Missed);
    }

    #[test]
    fn hits_on_no_label_are_false_alarms() {
        let text = "Dr. Pepper restocked at 2026-03-14T09:00:00Z for Jane";
        let spans = vec![Span::new(49, 53, "PERSON")];
        let hits = [hit(4, 10, "PERSON"), hit(24, 44, "DATE_TIME"), hit(49, 53, "PERSON")];
        let alarms = false_alarms(&spans, &hits);
        assert_eq!(alarms.len(), 2);
        let mut score = Score::default();
        score.add(0, &item(text, spans), &hits);
        assert_eq!(score.alarm_count, 2);
        assert_eq!(score.date_alarm_count(), 1);
        assert_eq!(score.overall.covered, 1);
        assert_eq!(score.overall.type_accuracy(), 1.0);
        assert_eq!(score.negatives, 0);
    }

    #[test]
    fn negative_texts_count_any_hit() {
        let mut score = Score::default();
        score.add(0, &item("jordan: build agent offline", vec![]), &[hit(0, 6, "PERSON")]);
        score.add(1, &item("next run: 2026-01-02T00:00:00Z", vec![]), &[hit(10, 30, "DATE_TIME")]);
        score.add(2, &item("/healthz ok", vec![]), &[]);
        assert_eq!(score.negatives, 3);
        assert_eq!(score.negatives_hit, 2);
        assert_eq!(score.negatives_hit_not_date, 1);
        assert_eq!(score.negatives_hit_by_entity.get("PERSON"), Some(&1));
        assert!((score.per_thousand_texts(score.alarm_count) - 666.666).abs() < 0.01);
    }

    #[test]
    fn optional_spans_neither_leak_nor_alarm() {
        let text = "Tucson, AZ 85719";
        let mut state = Span::new(8, 10, "LOCATION");
        state.optional = true;
        let spans = vec![Span::new(0, 6, "LOCATION"), state, Span::new(11, 16, "US_ZIP_CODE")];
        let hits = [hit(0, 6, "LOCATION"), hit(8, 16, "US_ZIP_CODE")];
        let mut score = Score::default();
        score.add(0, &item(text, spans), &hits);
        assert_eq!(score.overall.values, 2);
        assert_eq!(score.overall.covered, 2);
        assert_eq!(score.alarm_count, 0);
    }

    #[test]
    fn the_wrong_entity_is_covered_but_mistyped() {
        let text = "id 4482019";
        let mut score = Score::default();
        score.add(0, &item(text, vec![Span::new(3, 10, "MEDICAL_RECORD_NUMBER")]), &[hit(3, 10, "US_BANK_NUMBER")]);
        assert_eq!(score.overall.covered, 1);
        assert_eq!(score.overall.type_accuracy(), 0.0);
        assert_eq!(score.confusion.get(&("MEDICAL_RECORD_NUMBER".to_string(), "US_BANK_NUMBER".to_string())), Some(&1));
    }
}

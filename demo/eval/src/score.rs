//! Scoring detections against the labels.
//!
//! - A labeled value **leaks** unless the hits cover all of it. Only its letters and digits count,
//!   so `Smith, John` redacted as `<PERSON>, <PERSON>` is covered, while `maria.gonzalez@` with
//!   only `maria` redacted is a partial leak.
//! - **Character recall** is the share of those bytes covered.
//! - A hit that overlaps no labeled span, optional ones included, is a **false alarm**.
//! - **Type accuracy** is, for covered values, how often the hit overlapping the value most is
//!   of the value's entity.

use std::collections::BTreeMap;

use engine::Hit;

use crate::corpus::{Item, Span};

/// Whether a byte counts toward coverage: letters and digits, and every byte of a character
/// that isn't ASCII.
pub fn significant(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b >= 0x80
}

pub fn overlaps(h: &Hit, s: &Span) -> bool {
    h.start < s.end && s.start < h.end
}

/// How many of the span's significant bytes the hits cover, and how many it has.
pub fn coverage(text: &str, span: &Span, hits: &[Hit]) -> (usize, usize) {
    let bytes = text.as_bytes();
    let (mut covered, mut total) = (0, 0);
    for i in span.start..span.end.min(bytes.len()) {
        if !significant(bytes[i]) {
            continue;
        }
        total += 1;
        if hits.iter().any(|h| h.start <= i && i < h.end) {
            covered += 1;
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

/// The entity of the hit that overlaps the span most.
pub fn main_entity(span: &Span, hits: &[Hit]) -> Option<String> {
    let mut best: Option<(usize, &Hit)> = None;
    for h in hits {
        if !overlaps(h, span) {
            continue;
        }
        let n = h.end.min(span.end) - h.start.max(span.start);
        if best.map_or(true, |(m, _)| n > m) {
            best = Some((n, h));
        }
    }
    best.map(|(_, h)| h.entity.clone())
}

/// The hits that overlap no labeled span.
pub fn false_alarms<'a>(spans: &[Span], hits: &'a [Hit]) -> Vec<&'a Hit> {
    hits.iter().filter(|h| !spans.iter().any(|s| overlaps(h, s))).collect()
}

/// Tallies for a group of labeled values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub values: usize,
    pub covered: usize,
    pub partial: usize,
    pub missed: usize,
    pub bytes: usize,
    pub bytes_covered: usize,
    /// Covered values, and those whose main hit has the right entity.
    pub typed: usize,
    pub typed_right: usize,
}

fn share(a: usize, b: usize) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 / b as f64
    }
}

impl Counts {
    pub fn leak_rate(&self) -> f64 {
        share(self.partial + self.missed, self.values)
    }
    pub fn missed_rate(&self) -> f64 {
        share(self.missed, self.values)
    }
    pub fn partial_rate(&self) -> f64 {
        share(self.partial, self.values)
    }
    pub fn char_recall(&self) -> f64 {
        share(self.bytes_covered, self.bytes)
    }
    pub fn type_accuracy(&self) -> f64 {
        share(self.typed_right, self.typed)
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

/// A value that leaked, for `--show-misses`.
#[derive(Clone, Debug)]
pub struct Miss {
    pub item: usize,
    pub span: usize,
    pub outcome: Outcome,
}

/// A false alarm, for `--show-misses`.
#[derive(Clone, Debug)]
pub struct Alarm {
    pub item: usize,
    pub hit: Hit,
}

#[derive(Default)]
pub struct Score {
    pub texts: usize,
    /// Texts with no value that must be redacted.
    pub negatives: usize,
    pub overall: Counts,
    pub by_entity: BTreeMap<String, Counts>,
    pub by_category: BTreeMap<String, Counts>,
    pub by_origin: BTreeMap<String, Counts>,
    pub category_texts: BTreeMap<String, usize>,
    /// False alarms, by the hit's entity, over all texts.
    pub alarms_by_entity: BTreeMap<String, usize>,
    pub alarms_by_category: BTreeMap<String, usize>,
    pub alarms: usize,
    /// Negative texts with any hit, with any hit but a date, and with a hit of each entity.
    pub negatives_hit: usize,
    pub negatives_hit_not_date: usize,
    pub negatives_hit_by_entity: BTreeMap<String, usize>,
    /// For covered values whose main hit has another entity: (label, hit) and how often.
    pub confusion: BTreeMap<(String, String), usize>,
    pub misses: Vec<Miss>,
    pub alarm_list: Vec<Alarm>,
}

impl Score {
    /// Scores one text. `index` is its place in the corpus, for the samples.
    pub fn add(&mut self, index: usize, item: &Item, hits: &[Hit]) {
        self.texts += 1;
        *self.category_texts.entry(item.category.clone()).or_insert(0) += 1;
        let mut required = 0;
        for (si, span) in item.spans.iter().enumerate() {
            if span.optional {
                continue;
            }
            required += 1;
            let (covered, total) = coverage(&item.text, span, hits);
            let outcome = Outcome::of(covered, total);
            let typed = if outcome == Outcome::Covered {
                let entity = main_entity(span, hits).unwrap_or_default();
                if entity != span.entity {
                    *self.confusion.entry((span.entity.clone(), entity)).or_insert(0) += 1;
                }
                Some(main_entity(span, hits).as_deref() == Some(span.entity.as_str()))
            } else {
                self.misses.push(Miss { item: index, span: si, outcome });
                None
            };
            self.overall.add(outcome, covered, total, typed);
            self.by_entity.entry(span.entity.clone()).or_default().add(outcome, covered, total, typed);
            self.by_category.entry(item.category.clone()).or_default().add(outcome, covered, total, typed);
            if !span.origin.is_empty() {
                self.by_origin.entry(span.origin.clone()).or_default().add(outcome, covered, total, typed);
            }
        }
        let alarms = false_alarms(&item.spans, hits);
        self.alarms += alarms.len();
        *self.alarms_by_category.entry(item.category.clone()).or_insert(0) += alarms.len();
        for h in &alarms {
            *self.alarms_by_entity.entry(h.entity.clone()).or_insert(0) += 1;
            self.alarm_list.push(Alarm { item: index, hit: (*h).clone() });
        }
        if required == 0 {
            self.negatives += 1;
            if !alarms.is_empty() {
                self.negatives_hit += 1;
            }
            if alarms.iter().any(|h| h.entity != "DATE_TIME") {
                self.negatives_hit_not_date += 1;
            }
            let mut seen: Vec<&str> = alarms.iter().map(|h| h.entity.as_str()).collect();
            seen.sort();
            seen.dedup();
            for e in seen {
                *self.negatives_hit_by_entity.entry(e.to_string()).or_insert(0) += 1;
            }
        }
    }

    pub fn per_1000(&self, n: usize) -> f64 {
        share(n * 1000, self.texts)
    }

    pub fn date_alarms(&self) -> usize {
        self.alarms_by_entity.get("DATE_TIME").copied().unwrap_or(0)
    }

    pub fn negative_share(&self, n: usize) -> f64 {
        share(n, self.negatives)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(start: usize, end: usize, entity: &str) -> Hit {
        Hit { start, end, entity: entity.to_string(), score: 0.9, detector: "test".to_string() }
    }

    fn span(start: usize, end: usize, entity: &str) -> Span {
        Span { start, end, entity: entity.to_string(), origin: String::new(), optional: false }
    }

    fn item(text: &str, spans: Vec<Span>) -> Item {
        Item { id: "t".to_string(), category: "c".to_string(), text: text.to_string(), spans }
    }

    #[test]
    fn a_value_inside_a_hit_is_covered() {
        let text = "pt Jane Roe c/o chest pain";
        let s = span(3, 11, "PERSON");
        assert_eq!(coverage(text, &s, &[hit(0, 11, "PERSON")]), (7, 7));
        assert_eq!(Outcome::of(7, 7), Outcome::Covered);
    }

    #[test]
    fn punctuation_between_hits_does_not_count() {
        // "Smith, John" redacted as two names leaves only ", " behind.
        let text = "seen Smith, John today";
        let s = span(5, 16, "PERSON");
        let (c, t) = coverage(text, &s, &[hit(5, 10, "PERSON"), hit(12, 16, "PERSON")]);
        assert_eq!((c, t), (9, 9));
        assert_eq!(Outcome::of(c, t), Outcome::Covered);
    }

    #[test]
    fn a_value_half_covered_is_partial_and_leaks() {
        let text = "to maria.gonzalez@example.org";
        let s = span(3, 29, "EMAIL_ADDRESS");
        let (c, t) = coverage(text, &s, &[hit(3, 8, "PERSON")]);
        assert_eq!(c, 5);
        assert_eq!(Outcome::of(c, t), Outcome::Partial);
        let mut score = Score::default();
        score.add(0, &item(text, vec![s]), &[hit(3, 8, "PERSON")]);
        assert_eq!(score.overall.partial, 1);
        assert_eq!(score.overall.leak_rate(), 1.0);
        assert_eq!(score.alarms, 0);
    }

    #[test]
    fn a_value_no_hit_touches_is_missed() {
        let text = "MRN 00482913 ok";
        let s = span(4, 12, "MEDICAL_RECORD_NUMBER");
        assert_eq!(Outcome::of(coverage(text, &s, &[hit(13, 15, "PERSON")]).0, 8), Outcome::Missed);
    }

    #[test]
    fn hits_on_no_label_are_false_alarms() {
        let text = "Dr. Pepper restocked at 2026-03-14T09:00:00Z for Jane";
        let spans = vec![span(49, 53, "PERSON")];
        let hits = [hit(4, 10, "PERSON"), hit(24, 44, "DATE_TIME"), hit(49, 53, "PERSON")];
        let alarms = false_alarms(&spans, &hits);
        assert_eq!(alarms.len(), 2);
        let mut score = Score::default();
        score.add(0, &item(text, spans), &hits);
        assert_eq!(score.alarms, 2);
        assert_eq!(score.date_alarms(), 1);
        assert_eq!(score.overall.covered, 1);
        assert_eq!(score.overall.type_accuracy(), 1.0);
        // Not a negative text, so the negative shares don't move.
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
        assert!((score.per_1000(score.alarms) - 666.666).abs() < 0.01);
    }

    #[test]
    fn optional_spans_neither_leak_nor_alarm() {
        let text = "Tucson, AZ 85719";
        let mut state = span(8, 10, "LOCATION");
        state.optional = true;
        let spans = vec![span(0, 6, "LOCATION"), state, span(11, 16, "US_ZIP_CODE")];
        let hits = [hit(0, 6, "LOCATION"), hit(8, 16, "US_ZIP_CODE")];
        let mut score = Score::default();
        score.add(0, &item(text, spans), &hits);
        assert_eq!(score.overall.values, 2);
        assert_eq!(score.overall.covered, 2);
        assert_eq!(score.alarms, 0);
    }

    #[test]
    fn the_wrong_entity_is_covered_but_mistyped() {
        let text = "id 4482019";
        let mut score = Score::default();
        score.add(0, &item(text, vec![span(3, 10, "MEDICAL_RECORD_NUMBER")]), &[hit(3, 10, "US_BANK_NUMBER")]);
        assert_eq!(score.overall.covered, 1);
        assert_eq!(score.overall.type_accuracy(), 0.0);
        assert_eq!(score.confusion.get(&("MEDICAL_RECORD_NUMBER".to_string(), "US_BANK_NUMBER".to_string())), Some(&1));
    }
}

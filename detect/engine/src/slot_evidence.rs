use std::collections::HashMap;

use crate::log_templates::Gap;
use crate::recency::forget_least_recent_half;

pub const SLOT_DETECTOR: &str = "SlotEvidence";
const LOWEST_SHARE_TO_STAY_INFERRED: f64 = 0.8;
const MOST_ENUMERATED_VALUES: usize = 8;
const ENUMERATION_REPEATS: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotSettings {
    pub enabled: bool,
    pub min_observations: usize,
    pub min_share: f64,
    pub max_templates: usize,
    pub half_life: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inference {
    pub entity: String,
    pub share: f64,
}

struct EntityTally {
    entity: String,
    observations: f64,
    with_digits: f64,
    without_digits: f64,
}

#[derive(Default)]
struct GapEvidence {
    observations: f64,
    tallies: Vec<EntityTally>,
    distinct_values: Vec<u64>,
    has_open_values: bool,
    inferred: Option<String>,
}

#[derive(Default)]
struct SignatureEvidence {
    gaps: Vec<GapEvidence>,
    last_used: u64,
    revision: u64,
}

pub struct SlotEvidence {
    signatures: HashMap<u64, SignatureEvidence>,
    clock: u64,
}

impl GapEvidence {
    fn share(&self, entity: &str) -> f64 {
        let detected = self.tallies.iter().find(|tally| tally.entity == entity).map_or(0.0, |tally| tally.observations);
        if self.observations == 0.0 {
            0.0
        } else {
            detected / self.observations
        }
    }

    fn record(&mut self, gap: &Gap, entities: &[&str], settings: &SlotSettings) {
        if self.observations >= 2.0 * settings.half_life as f64 {
            self.age();
        }
        self.observations += 1.0;
        for entity in entities {
            let index = match self.tallies.iter().position(|tally| tally.entity == *entity) {
                Some(index) => index,
                None => {
                    self.tallies.push(EntityTally { entity: entity.to_string(), observations: 0.0, with_digits: 0.0, without_digits: 0.0 });
                    self.tallies.len() - 1
                }
            };
            let tally = &mut self.tallies[index];
            tally.observations += 1.0;
            if gap.has_digit {
                tally.with_digits += 1.0;
            } else {
                tally.without_digits += 1.0;
            }
        }
        if !self.has_open_values && !self.distinct_values.contains(&gap.value_hash) {
            if self.distinct_values.len() < MOST_ENUMERATED_VALUES {
                self.distinct_values.push(gap.value_hash);
            } else {
                self.has_open_values = true;
                self.distinct_values.clear();
            }
        }
        self.reconsider_inference(settings);
    }

    fn age(&mut self) {
        self.observations /= 2.0;
        for tally in &mut self.tallies {
            tally.observations /= 2.0;
            tally.with_digits /= 2.0;
            tally.without_digits /= 2.0;
        }
    }

    fn reconsider_inference(&mut self, settings: &SlotSettings) {
        if let Some(entity) = &self.inferred {
            if self.share(entity) < settings.min_share * LOWEST_SHARE_TO_STAY_INFERRED {
                self.inferred = None;
            }
        }
        if self.inferred.is_some() || self.observations < settings.min_observations as f64 {
            return;
        }
        let leading = self.tallies.iter().max_by(|left, right| left.observations.total_cmp(&right.observations));
        if let Some(leading) = leading {
            if leading.observations / self.observations >= settings.min_share {
                self.inferred = Some(leading.entity.clone());
            }
        }
    }

    fn inference_for(&self, gap: &Gap) -> Option<Inference> {
        let entity = self.inferred.as_ref()?;
        let tally = self.tallies.iter().find(|tally| tally.entity == *entity)?;
        let shape_was_seen = if gap.has_digit { tally.with_digits > 0.0 } else { tally.without_digits > 0.0 };
        shape_was_seen.then(|| Inference { entity: entity.clone(), share: self.share(entity) })
    }

    fn is_open(&self, settings: &SlotSettings) -> bool {
        self.has_open_values && self.observations >= settings.min_observations as f64
    }

    fn is_enumeration(&self, settings: &SlotSettings) -> bool {
        let enough_observations = self.observations >= settings.min_observations as f64;
        let each_value_repeats = self.observations >= ENUMERATION_REPEATS * self.distinct_values.len() as f64;
        !self.has_open_values && enough_observations && each_value_repeats
    }
}

impl SlotEvidence {
    pub fn new() -> SlotEvidence {
        SlotEvidence { signatures: HashMap::new(), clock: 0 }
    }

    pub fn record(&mut self, signature: u64, gaps: &[Gap], entities_by_gap: &[Vec<&str>], settings: &SlotSettings) {
        self.clock += 1;
        let evidence = self.signatures.entry(signature).or_default();
        evidence.last_used = self.clock;
        evidence.gaps.resize_with(gaps.len(), GapEvidence::default);
        let mut newly_inferred = false;
        for ((gap_evidence, gap), entities) in evidence.gaps.iter_mut().zip(gaps).zip(entities_by_gap) {
            let was_inferred = gap_evidence.inferred.is_some();
            gap_evidence.record(gap, entities, settings);
            newly_inferred |= !was_inferred && gap_evidence.inferred.is_some();
        }
        if newly_inferred {
            evidence.revision += 1;
        }
        if self.signatures.len() > settings.max_templates {
            forget_least_recent_half(&mut self.signatures, |evidence| evidence.last_used);
        }
    }

    pub fn revise(&mut self, signature: u64, settings: &SlotSettings) {
        self.clock += 1;
        let evidence = self.signatures.entry(signature).or_default();
        evidence.last_used = self.clock;
        evidence.revision += 1;
        if self.signatures.len() > settings.max_templates {
            forget_least_recent_half(&mut self.signatures, |evidence| evidence.last_used);
        }
    }

    pub fn revision(&self, signature: u64) -> u64 {
        self.signatures.get(&signature).map_or(0, |evidence| evidence.revision)
    }

    pub fn inference(&self, signature: u64, gap_index: usize, gap: &Gap) -> Option<Inference> {
        self.gap(signature, gap_index)?.inference_for(gap)
    }

    fn gap(&self, signature: u64, gap_index: usize) -> Option<&GapEvidence> {
        self.signatures.get(&signature)?.gaps.get(gap_index)
    }

    pub fn is_open(&self, signature: u64, gap_index: usize, settings: &SlotSettings) -> bool {
        self.gap(signature, gap_index).is_some_and(|gap| gap.is_open(settings))
    }

    pub fn is_enumeration(&self, signature: u64, gap_index: usize, settings: &SlotSettings) -> bool {
        self.gap(signature, gap_index).is_some_and(|gap| gap.is_enumeration(settings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: SlotSettings = SlotSettings { enabled: true, min_observations: 4, min_share: 0.5, max_templates: 100, half_life: 1000 };

    fn gap(value_hash: u64, has_digit: bool) -> Gap {
        Gap { start: 0, end: 1, tokens: (0, 1), value_hash, has_digit }
    }

    fn entities<'names>(names: &[&'names str]) -> Vec<Vec<&'names str>> {
        vec![names.to_vec()]
    }

    #[test]
    fn a_slot_mostly_detected_as_an_entity_is_inferred_for_values_of_a_seen_shape() {
        let mut evidence = SlotEvidence::new();
        for value in 0..3 {
            evidence.record(7, &[gap(value, true)], &entities(&["MEDICAL_RECORD_NUMBER"]), &SETTINGS);
        }
        assert_eq!(evidence.inference(7, 0, &gap(99, true)), None);
        assert_eq!(evidence.revision(7), 0);
        evidence.record(7, &[gap(3, true)], &entities(&[]), &SETTINGS);
        assert_eq!(evidence.revision(7), 1);
        let inferred = evidence.inference(7, 0, &gap(99, true)).unwrap();
        assert_eq!((inferred.entity.as_str(), inferred.share), ("MEDICAL_RECORD_NUMBER", 0.75));
        assert_eq!(evidence.inference(7, 0, &gap(99, false)), None);
    }

    #[test]
    fn a_slot_rarely_detected_is_not_inferred_and_an_inference_fades_with_its_evidence() {
        let mut evidence = SlotEvidence::new();
        for value in 0..10 {
            let found = if value % 4 == 0 { entities(&["PERSON"]) } else { entities(&[]) };
            evidence.record(1, &[gap(value, false)], &found, &SETTINGS);
        }
        assert_eq!(evidence.inference(1, 0, &gap(50, false)), None);
        for value in 0..10 {
            evidence.record(2, &[gap(value, false)], &entities(&["PERSON"]), &SETTINGS);
        }
        assert!(evidence.inference(2, 0, &gap(50, false)).is_some());
        for value in 10..40 {
            evidence.record(2, &[gap(value, false)], &entities(&[]), &SETTINGS);
        }
        assert_eq!(evidence.inference(2, 0, &gap(50, false)), None);
    }

    #[test]
    fn a_slot_with_few_repeating_values_is_an_enumeration() {
        let mut evidence = SlotEvidence::new();
        for round in 0..6 {
            evidence.record(3, &[gap(round % 3, false)], &entities(&[]), &SETTINGS);
            evidence.record(4, &[gap(round + 100, false)], &entities(&[]), &SETTINGS);
        }
        assert!(evidence.is_enumeration(3, 0, &SETTINGS));
        assert!(!evidence.is_enumeration(4, 0, &SETTINGS));
        for value in 200..220 {
            evidence.record(4, &[gap(value, false)], &entities(&[]), &SETTINGS);
        }
        assert!(!evidence.is_enumeration(4, 0, &SETTINGS));
    }
}

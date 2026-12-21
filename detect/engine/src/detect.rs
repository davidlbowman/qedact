use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::batcher::Batcher;
use crate::gate::Vocabulary;
use crate::keyed::keyed_value_hits;
use crate::policy::{Model, Policy};
use crate::recency::RecentCache;
use crate::template::{self, Boundary, Template};
use crate::REDACTED;

const LONGEST_CACHED_TEXT: usize = 2048;
const FEWEST_PHONE_NUMBER_DIGITS: usize = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub entity: String,
    pub score: f64,
    pub detector: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub cached: usize,
    pub analyzed: usize,
    pub elapsed: Duration,
    pub read_by_models: usize,
    pub reused_from_template: usize,
    pub skipped_by_gate: usize,
}

struct LoadedModel {
    config: Model,
    model: ner::Model,
}

type Slots = Vec<(usize, usize)>;

struct PatternScan {
    hits: Vec<Hit>,
    event_times: Vec<(usize, usize)>,
}

pub struct Detector {
    recognizers: patterns::Recognizers,
    event_times: patterns::EventTimes,
    models: Vec<LoadedModel>,
    cache: Mutex<RecentCache<Vec<Hit>>>,
    template_answers: Mutex<RecentCache<(Slots, Vec<Hit>)>>,
    vocabulary: Mutex<Vocabulary>,
    batcher: Batcher,
}

enum ModelPlan {
    Read { template: Option<Template> },
    CopyLeader { leader: usize, slots: Slots },
    ReuseTemplate { slots: Slots, hits: Vec<Hit> },
    Skip,
}

impl Detector {
    pub fn new(policy: &Policy, models_folder: &str, cache: usize) -> Result<Detector, String> {
        let mut models = Vec::new();
        for config in &policy.models {
            let path = if config.path.starts_with('/') { config.path.clone() } else { format!("{}/{}", models_folder.trim_end_matches('/'), config.path) };
            let model = ner::Model::load(&path, config.precision).map_err(|error| format!("model {}: {error}", config.name))?;
            models.push(LoadedModel { config: config.clone(), model });
        }
        Ok(Detector::with_models(models, cache, policy.template_cache, policy.gate.words))
    }

    pub fn patterns_only(cache: usize) -> Detector {
        Detector::with_models(Vec::new(), cache, 0, 0)
    }

    fn with_models(models: Vec<LoadedModel>, cache: usize, template_cache: usize, gate_words: usize) -> Detector {
        Detector {
            recognizers: patterns::Recognizers::new(),
            event_times: patterns::EventTimes::new(),
            models,
            cache: Mutex::new(RecentCache::new(cache)),
            template_answers: Mutex::new(RecentCache::new(template_cache)),
            vocabulary: Mutex::new(Vocabulary::new(gate_words)),
            batcher: Batcher::new(),
        }
    }

    pub fn forget_answers(&self) {
        self.cache.lock().unwrap().clear();
        self.template_answers.lock().unwrap().clear();
    }

    pub fn model_names(&self) -> Vec<String> {
        self.models.iter().map(|loaded| loaded.config.name.clone()).collect()
    }

    pub fn analyze(&self, texts: &[String], policy: &Policy) -> (Vec<Vec<Hit>>, Stats) {
        let started = Instant::now();
        let mut answers: Vec<Option<Vec<Hit>>> = vec![None; texts.len()];
        let mut stats = Stats::default();
        {
            let mut cache = self.cache.lock().unwrap();
            for (answer, text) in answers.iter_mut().zip(texts) {
                if text.len() < policy.min_length {
                    *answer = Some(Vec::new());
                } else if let Some(hits) = cache.get(text) {
                    *answer = Some(hits);
                    stats.cached += 1;
                }
            }
        }
        let unanswered: Vec<usize> = (0..texts.len()).filter(|&i| answers[i].is_none()).collect();
        stats.analyzed = unanswered.len();
        if !unanswered.is_empty() {
            let mut found: Vec<PatternScan> = unanswered.iter().map(|&i| self.scan_patterns(&texts[i], policy)).collect();
            if !self.models.is_empty() {
                let unanswered_texts: Vec<&str> = unanswered.iter().map(|&i| texts[i].as_str()).collect();
                for (scan, model_hits) in found.iter_mut().zip(self.model_hits(&unanswered_texts, policy, &mut stats)) {
                    scan.hits.extend(model_hits);
                }
            }
            let mut cache = self.cache.lock().unwrap();
            for (&i, scan) in unanswered.iter().zip(found) {
                let is_event_time = |hit: &Hit| scan.event_times.iter().any(|&span| lies_within_event_time(&texts[i], hit, span));
                let accepted = merge(
                    scan.hits.into_iter().filter(|hit| policy.accepts(&hit.entity, hit.score) && is_plausible(&texts[i], hit) && !is_event_time(hit)).collect(),
                );
                if texts[i].len() <= LONGEST_CACHED_TEXT {
                    cache.put(&texts[i], accepted.clone());
                }
                answers[i] = Some(accepted);
            }
        }
        stats.elapsed = started.elapsed();
        (answers.into_iter().map(Option::unwrap_or_default).collect(), stats)
    }

    fn plan_model_reads(&self, texts: &[&str], policy: &Policy, stats: &mut Stats) -> Vec<ModelPlan> {
        let mut template_answers = self.template_answers.lock().unwrap();
        let mut vocabulary = self.vocabulary.lock().unwrap();
        let mut leaders: HashMap<String, usize> = HashMap::new();
        let mut plans = Vec::with_capacity(texts.len());
        for (i, text) in texts.iter().enumerate() {
            if !text.chars().any(char::is_alphabetic) {
                plans.push(ModelPlan::Skip);
                continue;
            }
            let template = if policy.template_cache > 0 && text.len() <= LONGEST_CACHED_TEXT { template::template(text) } else { None };
            if let Some(template) = &template {
                if let Some((slots, hits)) = template_answers.get(&template.key) {
                    stats.reused_from_template += 1;
                    plans.push(ModelPlan::ReuseTemplate { slots, hits });
                    continue;
                }
                if let Some(&leader) = leaders.get(&template.key) {
                    stats.reused_from_template += 1;
                    plans.push(ModelPlan::CopyLeader { leader, slots: template.slots.clone() });
                    continue;
                }
            }
            if vocabulary.knows_every_word(text, policy.gate.known_after) {
                stats.skipped_by_gate += 1;
                plans.push(ModelPlan::Skip);
                continue;
            }
            if let Some(template) = &template {
                leaders.insert(template.key.clone(), i);
            }
            plans.push(ModelPlan::Read { template });
        }
        plans
    }

    fn model_hits(&self, texts: &[&str], policy: &Policy, stats: &mut Stats) -> Vec<Vec<Hit>> {
        let plans = self.plan_model_reads(texts, policy, stats);
        let to_read: Vec<usize> = (0..texts.len()).filter(|&i| matches!(plans[i], ModelPlan::Read { .. })).collect();
        stats.read_by_models = to_read.len();

        let mut hits: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
        if !to_read.is_empty() {
            let batch: Vec<String> = to_read.iter().map(|&i| texts[i].to_string()).collect();
            for (&i, found) in to_read.iter().zip(self.batcher.run_with_queued(batch, &|texts| self.read_with_models(texts))) {
                hits[i] = found;
            }
            self.remember(texts, &plans, &to_read, &hits, policy);
        }
        for i in 0..texts.len() {
            let moved = match &plans[i] {
                ModelPlan::ReuseTemplate { slots, hits: known } => move_hits(known, slots, &template::slots(texts[i])),
                ModelPlan::CopyLeader { leader, slots } => match &plans[*leader] {
                    ModelPlan::Read { template: Some(template) } => move_hits(&hits[*leader], &template.slots, slots),
                    _ => Vec::new(),
                },
                _ => continue,
            };
            hits[i] = moved;
        }
        hits
    }

    fn remember(&self, texts: &[&str], plans: &[ModelPlan], read: &[usize], hits: &[Vec<Hit>], policy: &Policy) {
        let mut template_answers = self.template_answers.lock().unwrap();
        let mut vocabulary = self.vocabulary.lock().unwrap();
        for &i in read {
            if policy.gate.known_after > 0 {
                let entities: Vec<(usize, usize)> = hits[i].iter().filter(|hit| !policy.ignores(&hit.entity)).map(|hit| (hit.start, hit.end)).collect();
                vocabulary.learn(texts[i], &entities);
            }
            if let ModelPlan::Read { template: Some(template) } = &plans[i] {
                template_answers.put(&template.key, (template.slots.clone(), hits[i].clone()));
            }
        }
    }

    fn read_with_models(&self, texts: &[&str]) -> Vec<Vec<Hit>> {
        let mut hits: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
        for loaded in &self.models {
            for (text_hits, entities) in hits.iter_mut().zip(loaded.model.entities_batch(texts)) {
                text_hits.extend(entities.into_iter().filter_map(|entity| entity_hit(&loaded.config, entity)));
            }
        }
        hits
    }

    fn scan_patterns(&self, text: &str, policy: &Policy) -> PatternScan {
        let mut hits: Vec<Hit> = self
            .recognizers
            .scan(text)
            .into_iter()
            .map(|hit| Hit { start: hit.start, end: hit.end, entity: hit.entity.to_string(), score: hit.score, detector: hit.recognizer.to_string() })
            .collect();
        hits.extend(keyed_value_hits(text, &patterns::keyed_values(text), policy));
        PatternScan { hits, event_times: self.event_times.spans(text) }
    }
}

fn is_plausible(text: &str, hit: &Hit) -> bool {
    let digits = || text[hit.start..hit.end].chars().filter(char::is_ascii_digit).count();
    hit.start < hit.end && (hit.entity != "PHONE_NUMBER" || digits() >= FEWEST_PHONE_NUMBER_DIGITS)
}

fn lies_within_event_time(text: &str, hit: &Hit, (start, end): (usize, usize)) -> bool {
    let overlaps = hit.start < end && start < hit.end;
    let attached = |outside: &str| !outside.chars().any(|character| character.is_whitespace() || character.is_ascii_digit());
    overlaps && attached(&text[hit.start..start.max(hit.start)]) && attached(&text[end.min(hit.end)..hit.end])
}

fn entity_hit(config: &Model, entity: ner::Entity) -> Option<Hit> {
    let mapped = config.labels.iter().find(|(label, _)| *label == entity.label)?.1.clone();
    let mut score = entity.score as f64;
    for (label, factor) in &config.low_scores {
        if *label == entity.label {
            score *= factor;
        }
    }
    Some(Hit { start: entity.start, end: entity.end, entity: mapped, score, detector: config.name.clone() })
}

fn move_hits(hits: &[Hit], from_slots: &[(usize, usize)], to_slots: &[(usize, usize)]) -> Vec<Hit> {
    if from_slots.len() != to_slots.len() {
        return Vec::new();
    }
    let map = |offset, boundary| template::map_offset(offset, from_slots, to_slots, boundary);
    hits.iter().map(|hit| Hit { start: map(hit.start, Boundary::Start), end: map(hit.end, Boundary::End), ..hit.clone() }).collect()
}

pub fn merge(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let spans: Vec<(usize, usize)> = hits.iter().map(|hit| (hit.start, hit.end)).collect();
    if hits.is_empty() || !splice::sorted(&spans) {
        return hits;
    }
    let mut merged: Vec<Hit> = Vec::new();
    for (start, end) in splice::merge(&spans) {
        let mut best: Option<&Hit> = None;
        for hit in &hits {
            if hit.start >= start && hit.end <= end && best.map_or(true, |best| hit.score > best.score) {
                best = Some(hit);
            }
        }
        if let Some(best) = best {
            merged.push(Hit { start, end, ..best.clone() });
        }
    }
    merged
}

pub fn redact(text: &str, hits: &[Hit]) -> String {
    let pieces: Vec<(usize, usize, Vec<u8>)> = hits.iter().map(|hit| (hit.start, hit.end, format!("<{}>", hit.entity).into_bytes())).collect();
    let bytes = text.as_bytes();
    if !splice::fits(&pieces, bytes.len()) {
        return REDACTED.to_string();
    }
    String::from_utf8(splice::splice(bytes, &pieces)).unwrap_or_else(|_| REDACTED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(start: usize, end: usize, entity: &str, score: f64) -> Hit {
        Hit { start, end, entity: entity.to_string(), score, detector: "test".to_string() }
    }

    #[test]
    fn forgotten_answers_are_detected_again_under_the_new_policy() {
        let detector = Detector::patterns_only(100);
        let texts = vec!["call 212-555-0123 or mail ada@example.org".to_string()];
        let everything = Policy::parse("").unwrap();
        let (hits, _) = detector.analyze(&texts, &everything);
        assert!(hits[0].iter().any(|hit| hit.entity == "EMAIL_ADDRESS"));
        let ignoring_email = Policy::parse("[detect]\nignore_entities = ['EMAIL_ADDRESS']").unwrap();
        let (_, stats) = detector.analyze(&texts, &ignoring_email);
        assert_eq!(stats.cached, 1);
        detector.forget_answers();
        let (hits, stats) = detector.analyze(&texts, &ignoring_email);
        assert_eq!(stats.cached, 0);
        assert!(!hits[0].iter().any(|hit| hit.entity == "EMAIL_ADDRESS"));
    }

    #[test]
    fn overlapping_hits_merge_under_the_best_scoring() {
        let merged = merge(vec![hit(10, 20, "DATE_TIME", 0.6), hit(0, 5, "PERSON", 0.9), hit(12, 25, "US_SSN", 0.85), hit(25, 30, "ZIP", 0.5)]);
        assert_eq!(merged, vec![hit(0, 5, "PERSON", 0.9), hit(10, 25, "US_SSN", 0.85), hit(25, 30, "ZIP", 0.5)]);
    }

    #[test]
    fn redaction_replaces_each_span_with_its_entity() {
        let text = "seen: Ada Okafor, MRN 12345678.";
        let hits = [hit(6, 16, "PERSON", 1.0), hit(18, 30, "MRN", 1.0)];
        assert_eq!(redact(text, &hits), "seen: <PERSON>, <MRN>.");
    }
}

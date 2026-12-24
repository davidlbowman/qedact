use hits::{merge, Hit};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::batcher::Batcher;
use crate::encoded::{encoded_texts, Encoded};
use crate::everyday_words::is_everyday_language;
use crate::gate::Vocabulary;
use crate::keyed::{is_placeholder, key_of_field, keyed_value_hits};
use crate::known_terms::is_a_known_term;
use crate::log_templates::{Gap, TemplateMatch, TemplateMiner};
use crate::machine_names::{is_titlecase, with_whole_numbers, MachineShapes};
use crate::policy::{Model, Policy};
use crate::readable::Readable;
use crate::recency::RecentCache;
use crate::record_numbers::{member_ids_after_people_and_places, numbers_after_names, with_prefix_letters};
use crate::slot_evidence::{SlotEvidence, SLOT_DETECTOR};
use crate::template::{self, Boundary, Template};
use crate::unverified::UnverifiedTokens;
use crate::whole_values::WholeValues;

const LONGEST_CACHED_TEXT: usize = 2048;
const FEWEST_PHONE_NUMBER_DIGITS: usize = 7;
const SHORTEST_LABELLED_IDENTIFIER: usize = 5;
const SCOPE_SEPARATOR: char = '\u{1f}';
const LABELLED_SLOT_SCORE: f64 = 0.85;
const SHORTEST_PLURAL_STEM: usize = 3;

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub cached: usize,
    pub analyzed: usize,
    pub elapsed: Duration,
    pub read_by_models: usize,
    pub reused_from_template: usize,
    pub skipped_by_gate: usize,
    pub inferred_from_slots: usize,
    pub redacted_by_strict: usize,
}

impl Stats {
    fn add(&mut self, other: &Stats) {
        self.cached += other.cached;
        self.analyzed += other.analyzed;
        self.elapsed += other.elapsed;
        self.read_by_models += other.read_by_models;
        self.reused_from_template += other.reused_from_template;
        self.skipped_by_gate += other.skipped_by_gate;
        self.inferred_from_slots += other.inferred_from_slots;
        self.redacted_by_strict += other.redacted_by_strict;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextOrigin {
    pub service: String,
    pub field: String,
}

impl TextOrigin {
    fn scope(&self) -> String {
        format!("{}{SCOPE_SEPARATOR}{}", self.service, self.field)
    }

    fn attribute_key(&self) -> Option<&str> {
        key_of_field(&self.field)
    }
}

struct LoadedModel {
    config: Model,
    model: ner::Model,
}

type Slots = Vec<(usize, usize)>;

struct PatternScan {
    hits: Vec<Hit>,
    event_times: Vec<(usize, usize)>,
    strict_safe_spans: Vec<(usize, usize)>,
}

#[derive(Clone)]
struct CachedAnswer {
    hits: Vec<Hit>,
    template_revision: Option<(u64, u64)>,
    strict_origin: Option<TextOrigin>,
}

struct Learning {
    templates: TemplateMiner,
    evidence: SlotEvidence,
    unverified: UnverifiedTokens,
}

pub struct Detector {
    event_times: patterns::EventTimes,
    machine_shapes: MachineShapes,
    whole_values: WholeValues,
    models: Vec<LoadedModel>,
    cache: Mutex<RecentCache<CachedAnswer>>,
    template_answers: Mutex<RecentCache<(Slots, Vec<Hit>)>>,
    vocabulary: Mutex<Vocabulary>,
    learning: Mutex<Learning>,
    batcher: Batcher,
}

enum ModelPlan {
    Read { template: Option<Template> },
    CopyLeader { leader: usize, slots: Slots },
    ReuseTemplate { from_slots: Slots, to_slots: Slots, hits: Vec<Hit> },
    Skip,
}

impl Detector {
    pub fn new(policy: &Policy, models_folder: &str, cache_size: usize) -> Result<Detector, String> {
        let mut models = Vec::new();
        for config in &policy.models {
            let path = if config.path.starts_with('/') { config.path.clone() } else { format!("{}/{}", models_folder.trim_end_matches('/'), config.path) };
            let aggregation = config.find_above.clone().map(ner::Aggregation::WordsAbove);
            let model = ner::Model::load_with_aggregation(&path, aggregation, config.precision).map_err(|error| format!("model {}: {error}", config.name))?;
            models.push(LoadedModel { config: config.clone(), model });
        }
        Ok(Detector::with_models(models, cache_size, policy.template_cache, policy.gate.words))
    }

    pub fn load(policy: &Policy, models_folder: Option<&str>, cache_size: usize) -> Result<Detector, String> {
        models_folder.map_or_else(|| Ok(Detector::patterns_only(cache_size)), |folder| Detector::new(policy, folder, cache_size))
    }

    pub fn patterns_only(cache_size: usize) -> Detector {
        Detector::with_models(Vec::new(), cache_size, 0, 0)
    }

    fn with_models(models: Vec<LoadedModel>, cache_size: usize, template_cache: usize, gate_words: usize) -> Detector {
        Detector {
            event_times: patterns::EventTimes::new(),
            machine_shapes: MachineShapes::new(),
            whole_values: WholeValues::new(),
            models,
            cache: Mutex::new(RecentCache::new(cache_size)),
            template_answers: Mutex::new(RecentCache::new(template_cache)),
            vocabulary: Mutex::new(Vocabulary::new(gate_words)),
            learning: Mutex::new(Learning { templates: TemplateMiner::new(), evidence: SlotEvidence::new(), unverified: UnverifiedTokens::new() }),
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

    pub fn analyze<Text: AsRef<str>>(&self, texts: &[Text], policy: &Policy) -> (Vec<Vec<Hit>>, Stats) {
        self.analyze_from(texts, &[], policy)
    }

    pub fn analyze_from<Text: AsRef<str>>(&self, texts: &[Text], origins: &[TextOrigin], policy: &Policy) -> (Vec<Vec<Hit>>, Stats) {
        let mut encoded_by_text: Vec<Vec<Encoded>> = texts.iter().map(|text| encoded_texts(text.as_ref())).collect();
        let (mut hits, mut stats) = self.analyze_as_read(texts, origins, policy);
        let decoded: Vec<String> = encoded_by_text.iter_mut().flatten().map(|found| std::mem::take(&mut found.decoded)).collect();
        if decoded.is_empty() {
            return (hits, stats);
        }
        let (hits_by_decoded, stats_inside) = self.analyze(&decoded, policy);
        stats.add(&stats_inside);
        let mut hits_inside = hits_by_decoded.into_iter();
        for (text_hits, text_encoded) in hits.iter_mut().zip(&encoded_by_text).filter(|(_, text_encoded)| !text_encoded.is_empty()) {
            text_hits.extend(text_encoded.iter().zip(&mut hits_inside).filter_map(|(found, inside)| found.covered_by(&inside)));
            *text_hits = merge(std::mem::take(text_hits));
        }
        (hits, stats)
    }

    fn analyze_as_read<Text: AsRef<str>>(&self, texts: &[Text], origins: &[TextOrigin], policy: &Policy) -> (Vec<Vec<Hit>>, Stats) {
        let readable_by_text: Vec<Option<Readable>> = texts.iter().map(|text| Readable::of(text.as_ref())).collect();
        let as_read: Vec<&str> = texts.iter().zip(&readable_by_text).map(|(text, readable)| readable.as_ref().map_or(text.as_ref(), |readable| readable.text(text.as_ref()))).collect();
        let (hits, stats) = self.analyze_readable(&as_read, origins, policy);
        if readable_by_text.iter().all(Option::is_none) {
            return (hits, stats);
        }
        let in_original = |(text_hits, readable): (Vec<Hit>, &Option<Readable>)| match readable {
            Some(readable) => text_hits.into_iter().map(|hit| readable.to_original(hit)).collect(),
            None => text_hits,
        };
        (hits.into_iter().zip(&readable_by_text).map(in_original).collect(), stats)
    }

    fn analyze_readable(&self, texts: &[&str], origins: &[TextOrigin], policy: &Policy) -> (Vec<Vec<Hit>>, Stats) {
        let started = Instant::now();
        let mut stats = Stats::default();
        let mut answers = self.cached_answers(texts, origins, policy, &mut stats);
        let unanswered: Vec<usize> = (0..texts.len()).filter(|&index| answers[index].is_none()).collect();
        stats.analyzed = unanswered.len();
        if !unanswered.is_empty() {
            let unanswered_texts: Vec<&str> = unanswered.iter().map(|&index| texts[index]).collect();
            let scans = self.scan_with_patterns_and_models(&unanswered_texts, policy, &mut stats);
            let accept = |(text, scan): (&&str, PatternScan)| (accepted_hits(text, scan.hits, &scan.event_times, policy, &self.whole_values), scan.strict_safe_spans);
            let accepted_scans: Vec<(Vec<Hit>, Vec<(usize, usize)>)> = unanswered_texts.iter().zip(scans).map(accept).collect();
            let mut cache = self.cache.lock().unwrap();
            let mut learning = self.learning.lock().unwrap();
            for ((index, text), (accepted, strict_safe_spans)) in unanswered.into_iter().zip(unanswered_texts).zip(accepted_scans) {
                let learned = if policy.slots.enabled || policy.is_strict() {
                    let lesson = Lesson { text, origin: origins.get(index), strict_safe_spans: &strict_safe_spans, policy };
                    learning.apply(lesson, accepted, &mut stats)
                } else {
                    CachedAnswer { hits: accepted, template_revision: None, strict_origin: None }
                };
                let answered = if text.len() <= LONGEST_CACHED_TEXT {
                    let answered = learned.hits.clone();
                    cache.put(text, learned);
                    answered
                } else {
                    learned.hits
                };
                answers[index] = Some(answered);
            }
        }
        stats.elapsed = started.elapsed();
        (answers.into_iter().map(Option::unwrap_or_default).collect(), stats)
    }

    fn cached_answers(&self, texts: &[&str], origins: &[TextOrigin], policy: &Policy, stats: &mut Stats) -> Vec<Option<Vec<Hit>>> {
        let mut cache = self.cache.lock().unwrap();
        let learning = self.learning.lock().unwrap();
        let answer = |(index, text): (usize, &&str)| {
            if text.len() < policy.min_length {
                return Some(Vec::new());
            }
            let cached = cache.get(text).filter(|cached| learning.is_current(cached) && has_strict_origin(cached, policy, origins.get(index)))?;
            stats.cached += 1;
            Some(cached.hits.clone())
        };
        texts.iter().enumerate().map(answer).collect()
    }

    fn scan_with_patterns_and_models(&self, texts: &[&str], policy: &Policy, stats: &mut Stats) -> Vec<PatternScan> {
        let mut scans: Vec<PatternScan> = texts.iter().map(|text| self.scan_patterns(text, policy)).collect();
        if !self.models.is_empty() {
            for ((scan, text), guesses) in scans.iter_mut().zip(texts).zip(self.model_hits(texts, policy, stats)) {
                let is_explained = |guess: &Hit| self.machine_shapes.explain(text, guess) || is_a_known_term(text, guess) || is_a_label(text, guess, policy) || is_everyday_language(text, guess);
                scan.hits.extend(guesses.into_iter().filter(|guess| !is_explained(guess)).map(|guess| with_prefix_letters(text, with_whole_numbers(text, guess))));
            }
        }
        scans
    }

    fn plan_model_reads(&self, texts: &[&str], policy: &Policy, stats: &mut Stats) -> Vec<ModelPlan> {
        let is_worded: Vec<bool> = texts.iter().map(|text| text.chars().any(char::is_alphabetic)).collect();
        let template_of = |(text, &is_worded): (&&str, &bool)| if is_worded && policy.template_cache > 0 && text.len() <= LONGEST_CACHED_TEXT { template::template(text) } else { None };
        let templates: Vec<Option<Template>> = texts.iter().zip(&is_worded).map(template_of).collect();
        let mut template_answers = self.template_answers.lock().unwrap();
        let mut vocabulary = self.vocabulary.lock().unwrap();
        let mut leaders: HashMap<String, usize> = HashMap::new();
        let mut plans = Vec::with_capacity(texts.len());
        for ((index, text), template) in texts.iter().enumerate().zip(templates) {
            if !is_worded[index] {
                plans.push(ModelPlan::Skip);
                continue;
            }
            if let Some(template) = &template {
                if let Some((from_slots, hits)) = template_answers.get(&template.key).cloned() {
                    stats.reused_from_template += 1;
                    plans.push(ModelPlan::ReuseTemplate { from_slots, to_slots: template.slots.clone(), hits });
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
                leaders.insert(template.key.clone(), index);
            }
            plans.push(ModelPlan::Read { template });
        }
        plans
    }

    fn model_hits(&self, texts: &[&str], policy: &Policy, stats: &mut Stats) -> Vec<Vec<Hit>> {
        let plans = self.plan_model_reads(texts, policy, stats);
        let to_read: Vec<usize> = (0..texts.len()).filter(|&index| matches!(plans[index], ModelPlan::Read { .. })).collect();
        stats.read_by_models = to_read.len();

        let mut hits: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
        if !to_read.is_empty() {
            let batch: Vec<String> = to_read.iter().map(|&index| texts[index].to_string()).collect();
            for (&index, found) in to_read.iter().zip(self.batcher.run_with_queued(batch, &|texts| self.read_with_models(texts))) {
                hits[index] = found;
            }
            self.remember(texts, &plans, &to_read, &hits, policy);
        }
        for index in 0..texts.len() {
            let moved = match &plans[index] {
                ModelPlan::ReuseTemplate { from_slots, to_slots, hits: known } => move_hits(known, from_slots, to_slots),
                ModelPlan::CopyLeader { leader, slots } => match &plans[*leader] {
                    ModelPlan::Read { template: Some(template) } => move_hits(&hits[*leader], &template.slots, slots),
                    _ => Vec::new(),
                },
                _ => continue,
            };
            hits[index] = moved;
        }
        hits
    }

    fn remember(&self, texts: &[&str], plans: &[ModelPlan], read_indexes: &[usize], hits: &[Vec<Hit>], policy: &Policy) {
        let mut template_answers = self.template_answers.lock().unwrap();
        let mut vocabulary = self.vocabulary.lock().unwrap();
        for &index in read_indexes {
            if policy.gate.known_after > 0 {
                let entities: Vec<(usize, usize)> = hits[index].iter().filter(|hit| !policy.ignores(&hit.entity)).map(|hit| (hit.start, hit.end)).collect();
                vocabulary.learn(texts[index], &entities);
            }
            if let ModelPlan::Read { template: Some(template) } = &plans[index] {
                template_answers.put(&template.key, (template.slots.clone(), hits[index].clone()));
            }
        }
    }

    fn read_with_models(&self, texts: &[&str]) -> Vec<Vec<Hit>> {
        let mut hits: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
        let models: Vec<&ner::Model> = self.models.iter().map(|loaded| &loaded.model).collect();
        for (loaded, entities_by_text) in self.models.iter().zip(ner::entities_of_each(&models, texts)) {
            for (text_hits, entities) in hits.iter_mut().zip(entities_by_text) {
                text_hits.extend(entities.into_iter().filter_map(|entity| entity_hit(&loaded.config, entity)));
            }
        }
        hits
    }

    fn scan_patterns(&self, text: &str, policy: &Policy) -> PatternScan {
        let mut hits: Vec<Hit> = policy
            .recognizers
            .scan(text)
            .into_iter()
            .map(|hit| Hit { start: hit.start, end: hit.end, entity: hit.entity.to_string(), score: hit.score, detector: hit.recognizer.to_string() })
            .collect();
        let keyed_values = patterns::keyed_values(text);
        hits.extend(keyed_value_hits(text, &keyed_values, policy));
        let event_times = self.event_times.spans(text);
        let strict_safe_spans = if policy.is_strict() { strict_safe_spans(&keyed_values, &event_times, policy) } else { Vec::new() };
        PatternScan { hits, event_times, strict_safe_spans }
    }
}

fn accepted_hits(text: &str, hits: Vec<Hit>, event_times: &[(usize, usize)], policy: &Policy, whole_values: &WholeValues) -> Vec<Hit> {
    let is_event_time = |hit: &Hit| hit.detector != patterns::POLICY_RECOGNIZER && event_times.iter().any(|&span| lies_within_event_time(text, hit, span));
    let counted = hits.into_iter().filter(|hit| policy.accepts(&hit.entity, hit.score) && is_plausible(text, hit) && !is_event_time(hit)).collect();
    let accepted = merge(whole_values.widen(text, counted));
    let neighbours = numbers_after_names(text, &accepted).into_iter().chain(member_ids_after_people_and_places(text, &accepted));
    let after_names: Vec<Hit> = neighbours.filter(|hit| policy.accepts(&hit.entity, hit.score)).collect();
    if after_names.is_empty() {
        return accepted;
    }
    merge(accepted.into_iter().chain(after_names).collect())
}

fn strict_origin(policy: &Policy, origin: Option<&TextOrigin>) -> Option<TextOrigin> {
    policy.is_strict().then(|| origin.cloned().unwrap_or_default())
}

fn has_strict_origin(cached: &CachedAnswer, policy: &Policy, origin: Option<&TextOrigin>) -> bool {
    match (&cached.strict_origin, policy.is_strict()) {
        (None, false) => true,
        (Some(cached_origin), true) => origin.map_or_else(|| *cached_origin == TextOrigin::default(), |origin| cached_origin == origin),
        _ => false,
    }
}

struct Lesson<'scan> {
    text: &'scan str,
    origin: Option<&'scan TextOrigin>,
    strict_safe_spans: &'scan [(usize, usize)],
    policy: &'scan Policy,
}

impl Learning {
    fn is_current(&self, cached: &CachedAnswer) -> bool {
        cached.template_revision.map_or(true, |(signature, revision)| self.evidence.revision(signature) == revision)
    }

    fn apply(&mut self, lesson: Lesson, accepted: Vec<Hit>, stats: &mut Stats) -> CachedAnswer {
        let Lesson { text, origin, strict_safe_spans, policy } = lesson;
        let scope = origin.map(TextOrigin::scope).unwrap_or_default();
        let template = self.templates.observe(&scope, text, policy.slots.max_templates);
        let mut added = Vec::new();
        if let (Some(template), true) = (&template, policy.slots.enabled) {
            added.extend(self.infer_from_slots(text, template, &accepted, policy));
            stats.inferred_from_slots += added.len();
        }
        let allowed_attribute = origin.and_then(TextOrigin::attribute_key).is_some_and(|key| policy.strict_allows_key(key));
        if policy.is_strict() && !allowed_attribute {
            let strict_hits = self.strict_hits(text, template.as_ref(), strict_safe_spans, policy);
            stats.redacted_by_strict += strict_hits.iter().filter(|hit| !is_covered(&accepted, hit.start, hit.end)).count();
            added.extend(strict_hits);
        }
        let template_revision = template.map(|template| (template.signature, self.evidence.revision(template.signature)));
        let hits = if added.is_empty() {
            accepted
        } else {
            added.extend(accepted);
            merge(added)
        };
        CachedAnswer { hits, template_revision, strict_origin: strict_origin(policy, origin) }
    }

    fn infer_from_slots(&mut self, text: &str, template: &TemplateMatch, accepted: &[Hit], policy: &Policy) -> Vec<Hit> {
        let entities_by_gap: Vec<Vec<&str>> = template.gaps.iter().map(|gap| entities_overlapping(accepted, gap)).collect();
        self.evidence.record(template.signature, &template.gaps, &entities_by_gap, &policy.slots);
        let mut inferred = Vec::new();
        for (index, gap) in template.gaps.iter().enumerate() {
            let value = &text[gap.start..gap.end];
            if is_covered(accepted, gap.start, gap.end) || is_placeholder(value) || is_an_option(value) || patterns::is_shared_account(value) {
                continue;
            }
            let from_evidence = self.evidence.inference(template.signature, index, gap).map(|inference| (inference.entity, inference.share));
            let Some((entity, score)) = from_evidence.or_else(|| self.labelled_slot_entity(text, template, index, policy)) else { continue };
            let hit = Hit { start: gap.start, end: gap.end, entity, score, detector: SLOT_DETECTOR.to_string() };
            if policy.accepts(&hit.entity, hit.score) && is_plausible(text, &hit) {
                inferred.push(hit);
            }
        }
        inferred
    }

    fn labelled_slot_entity(&self, text: &str, template: &TemplateMatch, index: usize, policy: &Policy) -> Option<(String, f64)> {
        let gap = &template.gaps[index];
        let is_open_identifier = gap.has_digit && gap.end - gap.start >= SHORTEST_LABELLED_IDENTIFIER && self.evidence.is_open(template.signature, index, &policy.slots);
        let label_position = gap.tokens.0.checked_sub(1)?;
        if !is_open_identifier || !template.static_positions[label_position] {
            return None;
        }
        let label = &template.tokens[label_position];
        let entity = keyed_entity_of_label(&text[label.start..label.end], policy)?;
        Some((entity.to_string(), LABELLED_SLOT_SCORE))
    }

    fn strict_hits(&mut self, text: &str, template: Option<&TemplateMatch>, safe_spans: &[(usize, usize)], policy: &Policy) -> Vec<Hit> {
        let Some(template) = template else {
            return self.unverified.hits(text, &[], safe_spans, policy.strict_shapes);
        };
        let min_observations = policy.slots.min_observations as u64;
        if template.observations == min_observations {
            self.evidence.revise(template.signature, &policy.slots);
        }
        let is_known = template.observations >= min_observations;
        let mut verified: Vec<bool> = template.static_positions.iter().map(|&is_static| is_known && is_static).collect();
        for (index, gap) in template.gaps.iter().enumerate() {
            if self.evidence.is_enumeration(template.signature, index, &policy.slots) {
                verified[gap.tokens.0..gap.tokens.1].iter_mut().for_each(|token_verified| *token_verified = true);
            }
        }
        self.unverified.hits(text, &verified, safe_spans, policy.strict_shapes)
    }
}

fn keyed_entity_of_label<'policy>(label: &str, policy: &'policy Policy) -> Option<&'policy str> {
    let singular = label.strip_suffix('s').filter(|stem| stem.len() >= SHORTEST_PLURAL_STEM);
    policy.keyed_value_entity(label).or_else(|| singular.and_then(|stem| policy.keyed_value_entity(stem)))
}

fn entities_overlapping<'hits>(hits: &'hits [Hit], gap: &Gap) -> Vec<&'hits str> {
    let mut entities: Vec<&str> = Vec::new();
    for hit in hits.iter().filter(|hit| hit.start < gap.end && gap.start < hit.end) {
        if !entities.contains(&hit.entity.as_str()) {
            entities.push(hit.entity.as_str());
        }
    }
    entities
}

fn is_an_option(value: &str) -> bool {
    value.strip_prefix('-').is_some_and(|name| name.trim_start_matches('-').starts_with(|character: char| character.is_ascii_alphabetic()) && (name.len() == 1 || name.starts_with('-')))
}

fn is_covered(hits: &[Hit], start: usize, end: usize) -> bool {
    hits.iter().any(|hit| hit.start <= start && end <= hit.end)
}

fn is_identifier_like_key(key: &str) -> bool {
    key.chars().all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || matches!(character, '_' | '.' | '-' | '@'))
        || key.contains(['_', '.'])
}

fn strict_safe_spans(keyed_values: &[patterns::KeyedValue], event_times: &[(usize, usize)], policy: &Policy) -> Vec<(usize, usize)> {
    let mut spans = event_times.to_vec();
    for keyed in keyed_values {
        if is_identifier_like_key(keyed.key) {
            spans.push((keyed.key_start, keyed.key_start + keyed.key.len()));
        }
        if policy.strict_allows_key(keyed.key) {
            spans.push((keyed.start, keyed.end));
        }
    }
    spans
}

fn is_a_label(text: &str, guess: &Hit, policy: &Policy) -> bool {
    let guessed = &text[guess.start..guess.end];
    matches!(guess.entity.as_str(), "PERSON" | "LOCATION")
        && guessed.chars().all(char::is_alphabetic)
        && !is_titlecase(guessed)
        && (policy.recognizers.is_context_word(guessed) || policy.keyed_value_entity(guessed).is_some())
}

fn is_plausible(text: &str, hit: &Hit) -> bool {
    let value = &text[hit.start..hit.end];
    let is_followed_by_a_letter = || text[hit.end..].starts_with(char::is_alphabetic);
    let is_inside_a_path = || text[..hit.start].ends_with('/') && !text[..hit.start].ends_with("//");
    match hit.entity.as_str() {
        _ if value.is_empty() => false,
        "PHONE_NUMBER" => value.chars().filter(char::is_ascii_digit).count() >= FEWEST_PHONE_NUMBER_DIGITS && !value.ends_with(char::is_alphabetic) && !is_followed_by_a_letter(),
        "URL" => value.contains("://") || !(is_followed_by_a_letter() || is_inside_a_path()),
        _ => true,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unverified::UNVERIFIED_ENTITY;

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

    fn values_found(detector: &Detector, text: &str, policy: &Policy) -> Vec<(String, String)> {
        let hits = detector.analyze(&[text.to_string()], policy).0.remove(0);
        hits.into_iter().map(|hit| (text[hit.start..hit.end].to_string(), hit.entity)).collect()
    }

    #[test]
    fn an_identifier_slot_after_a_sensitive_label_is_redacted_once_the_slot_is_known_to_vary() {
        let detector = Detector::patterns_only(0);
        let policy = Policy::parse("[detect.keyed_values]\nPERSON = ['patient']").unwrap();
        let line = |id: &str| format!("fetch /api/patients/{id}/documents -> 200");
        let unseen = "R9520221K";
        assert!(values_found(&detector, &line(unseen), &policy).is_empty());
        for number in 0..9 {
            values_found(&detector, &line(&format!("E{}K", 4_000_017 * (number + 3))), &policy);
        }
        assert_eq!(values_found(&detector, &line(unseen), &policy), vec![(unseen.to_string(), "PERSON".to_string())]);
    }

    #[test]
    fn a_short_number_after_a_sensitive_label_is_a_count() {
        let detector = Detector::patterns_only(0);
        let policy = Policy::parse("[detect.keyed_values]\nPERSON = ['last']").unwrap();
        for days in 300..312 {
            assert!(values_found(&detector, &format!("appointments in the last {days} days"), &policy).is_empty());
        }
    }

    #[test]
    fn labels_measurements_and_file_names_are_not_values() {
        let policy = Policy::parse("[detect.keyed_values]\nPERSON = ['patient']").unwrap();
        let is_label = |text: &str| is_a_label(text, &hit(0, text.len(), "PERSON", 0.9), &policy);
        assert!(is_label("SSN") && is_label("patient") && !is_label("Mobile") && !is_label("Okafor"));
        assert!(!is_plausible("404 4861ms", &hit(0, 8, "PHONE_NUMBER", 0.9)) && is_plausible("212 555 0123", &hit(0, 12, "PHONE_NUMBER", 0.9)));
        assert!(!is_plausible("urllib3/pool.py", &hit(8, 15, "URL", 0.9)) && is_plausible("see https://pool.py", &hit(12, 19, "URL", 0.9)));
    }

    #[test]
    fn a_slot_the_detectors_mostly_find_is_redacted_where_they_miss_it() {
        let detector = Detector::patterns_only(0);
        let policy = Policy::parse("").unwrap();
        let line = |recipient: &str| format!("notify sent to {recipient} ok");
        let missed = "ada.okafor-at-example";
        assert!(values_found(&detector, &line(missed), &policy).is_empty());
        for name in ["bo", "cy", "di", "ed", "fa", "gu", "ha", "io", "ju"] {
            assert_eq!(values_found(&detector, &line(&format!("{name}@example.org")), &policy).len(), 1);
        }
        assert_eq!(values_found(&detector, &line(missed), &policy), vec![(missed.to_string(), "EMAIL_ADDRESS".to_string())]);
    }

    #[test]
    fn strict_mode_redacts_what_nothing_shows_safe() {
        let detector = Detector::patterns_only(0);
        let policy = Policy::parse("[detect]\nmode = 'strict'").unwrap();
        let found = values_found(&detector, "GET /health 200 in 31ms for H90303283 by jdoe", &policy);
        let values: Vec<&str> = found.iter().map(|(value, _)| value.as_str()).collect();
        assert!(values.contains(&"H90303283") && values.contains(&"jdoe"), "{values:?}");
        assert!(!values.contains(&"200") && !values.contains(&"31ms") && !values.contains(&"GET"), "{values:?}");
        assert!(found.iter().all(|(_, entity)| entity == UNVERIFIED_ENTITY));
        assert_eq!(values_found(&detector, "E1058347", &policy), vec![("E1058347".to_string(), UNVERIFIED_ENTITY.to_string())]);
        let named = values_found(&detector, "seen ada@example.org today", &policy);
        assert!(named.contains(&("ada@example.org".to_string(), "EMAIL_ADDRESS".to_string())), "{named:?}");
    }

    #[test]
    fn a_strict_answer_is_not_reused_for_another_field() {
        let policy = Policy::parse("[detect]\nmode = 'strict'").unwrap();
        let from = |field: &str| TextOrigin { service: "clinic-api".to_string(), field: field.to_string() };
        let texts = ["E1058347".to_string()];
        let detector = Detector::patterns_only(100);
        let hits_in = |field: &str| detector.analyze_from(&texts, &[from(field)], &policy).0.remove(0).len();
        assert_eq!(hits_in("resource.attributes[host.name]"), 0);
        assert_eq!(hits_in("span.attributes[visit.code]"), 1);
        assert_eq!(hits_in("resource.attributes[host.name]"), 0);
    }
}

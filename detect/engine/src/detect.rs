//! Detection: the pattern recognizers and the name models over each text, the policy's
//! thresholds, and overlapping detections merged. Results are cached by text, since telemetry
//! repeats itself.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::gate::Vocabulary;
use crate::policy::{Model, Policy};
use crate::template;
use crate::REDACTED;

/// One detection, in byte offsets of its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub entity: String,
    pub score: f64,
    /// The recognizer or model that found it.
    pub detector: String,
}

/// How a batch went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub cached: usize,
    pub analyzed: usize,
    pub elapsed: Duration,
    /// Of the analyzed texts, those the name models read, those that took the models' answer
    /// for another text of their template, and those the gate let past them.
    pub modeled: usize,
    pub templated: usize,
    pub gated: usize,
}

struct Loaded {
    config: Model,
    model: ner::Model,
}

pub struct Detector {
    patterns: patterns::Recognizers,
    models: Vec<Loaded>,
    cache: Mutex<Cache<Vec<Hit>>>,
    /// For each template, the runs of the text the models read, and what they found there.
    templates: Mutex<Cache<(Vec<(usize, usize)>, Vec<Hit>)>>,
    vocabulary: Mutex<Vocabulary>,
    batcher: Batcher,
}

/// Texts this long or shorter are cached.
const CACHED_TEXT: usize = 2048;

/// What the name models answer for a text: read it, take a template's answer, or pass it by.
enum Plan {
    Read { key: Option<template::Template> },
    Follow { leader: usize, runs: Vec<(usize, usize)> },
    Known { runs: Vec<(usize, usize)>, hits: Vec<Hit> },
    Pass,
}

impl Detector {
    /// Loads the policy's models from inside `models_dir`.
    pub fn new(policy: &Policy, models_dir: &str, cache: usize) -> Result<Detector, String> {
        let mut models = Vec::new();
        for config in &policy.models {
            let path = if config.path.starts_with('/') { config.path.clone() } else { format!("{}/{}", models_dir.trim_end_matches('/'), config.path) };
            let model = ner::Model::load_in(&path, config.precision).map_err(|e| format!("model {}: {e}", config.name))?;
            models.push(Loaded { config: config.clone(), model });
        }
        Ok(Detector {
            patterns: patterns::Recognizers::new(),
            models,
            cache: Mutex::new(Cache::new(cache)),
            templates: Mutex::new(Cache::new(policy.template_cache)),
            vocabulary: Mutex::new(Vocabulary::new(policy.gate_words)),
            batcher: Batcher::new(),
        })
    }

    /// A detector with the pattern recognizers and no models, for tests.
    pub fn patterns_only(cache: usize) -> Detector {
        Detector {
            patterns: patterns::Recognizers::new(),
            models: Vec::new(),
            cache: Mutex::new(Cache::new(cache)),
            templates: Mutex::new(Cache::new(0)),
            vocabulary: Mutex::new(Vocabulary::new(0)),
            batcher: Batcher::new(),
        }
    }

    /// The names of the models it runs.
    pub fn model_names(&self) -> Vec<String> {
        self.models.iter().map(|m| m.config.name.clone()).collect()
    }

    /// The detections in each text that the policy accepts, merged where they overlap.
    pub fn analyze(&self, texts: &[String], policy: &Policy) -> (Vec<Vec<Hit>>, Stats) {
        let started = Instant::now();
        let mut out: Vec<Option<Vec<Hit>>> = vec![None; texts.len()];
        let mut stats = Stats::default();
        {
            let mut cache = self.cache.lock().unwrap();
            for (i, t) in texts.iter().enumerate() {
                if t.len() < policy.min_length {
                    out[i] = Some(Vec::new());
                } else if let Some(hits) = cache.get(t) {
                    out[i] = Some(hits);
                    stats.cached += 1;
                }
            }
        }
        let todo: Vec<usize> = (0..texts.len()).filter(|i| out[*i].is_none()).collect();
        stats.analyzed = todo.len();
        if !todo.is_empty() {
            let mut found: Vec<Vec<Hit>> = Vec::with_capacity(todo.len());
            for &i in &todo {
                found.push(self.pattern_hits(&texts[i]));
            }
            if !self.models.is_empty() {
                let model_hits = self.model_hits(&todo.iter().map(|&i| texts[i].as_str()).collect::<Vec<_>>(), policy, &mut stats);
                for (j, hits) in model_hits.into_iter().enumerate() {
                    found[j].extend(hits);
                }
            }
            let mut cache = self.cache.lock().unwrap();
            for (j, hits) in found.into_iter().enumerate() {
                let i = todo[j];
                let accepted = merge(hits.into_iter().filter(|h| policy.accepts(&h.entity, h.score) && h.start < h.end).collect());
                if texts[i].len() <= CACHED_TEXT {
                    cache.put(&texts[i], accepted.clone());
                }
                out[i] = Some(accepted);
            }
        }
        stats.elapsed = started.elapsed();
        (out.into_iter().map(|h| h.unwrap_or_default()).collect(), stats)
    }

    /// What the name models find in each text, all of them at once. Names need letters, so a
    /// text without any isn't read. A text of a template whose answer is kept takes that, as
    /// does one whose template another text of the batch has; one whose words the gate knows
    /// is passed by; the rest are read.
    fn model_hits(&self, texts: &[&str], policy: &Policy, stats: &mut Stats) -> Vec<Vec<Hit>> {
        let mut plans: Vec<Plan> = Vec::with_capacity(texts.len());
        {
            let mut templates = self.templates.lock().unwrap();
            let mut vocabulary = self.vocabulary.lock().unwrap();
            let mut leaders: HashMap<String, usize> = HashMap::new();
            for (j, text) in texts.iter().enumerate() {
                if !text.chars().any(|c| c.is_alphabetic()) {
                    plans.push(Plan::Pass);
                    continue;
                }
                let key = if policy.template_cache > 0 && text.len() <= CACHED_TEXT { template::template(text) } else { None };
                if let Some(t) = &key {
                    if let Some((runs, hits)) = templates.get(&t.key) {
                        stats.templated += 1;
                        plans.push(Plan::Known { runs, hits });
                        continue;
                    }
                    if let Some(&leader) = leaders.get(&t.key) {
                        stats.templated += 1;
                        plans.push(Plan::Follow { leader, runs: t.runs.clone() });
                        continue;
                    }
                }
                if vocabulary.knows(text, policy.known_after) {
                    stats.gated += 1;
                    plans.push(Plan::Pass);
                    continue;
                }
                if let Some(t) = &key {
                    leaders.insert(t.key.clone(), j);
                }
                plans.push(Plan::Read { key });
            }
        }
        let read: Vec<usize> = (0..texts.len()).filter(|&j| matches!(plans[j], Plan::Read { .. })).collect();
        stats.modeled = read.len();

        let mut hits: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
        if !read.is_empty() {
            let batch: Vec<String> = read.iter().map(|&j| texts[j].to_string()).collect();
            for (k, found_here) in self.batcher.run(batch, &|texts| self.read(texts)).into_iter().enumerate() {
                hits[read[k]] = found_here;
            }
            let mut templates = self.templates.lock().unwrap();
            let mut vocabulary = self.vocabulary.lock().unwrap();
            for &j in &read {
                if policy.known_after > 0 {
                    let entities: Vec<(usize, usize)> = hits[j].iter().filter(|h| !policy.ignores(&h.entity)).map(|h| (h.start, h.end)).collect();
                    vocabulary.learn(texts[j], &entities);
                }
                if let Plan::Read { key: Some(t) } = &plans[j] {
                    templates.put(&t.key, (t.runs.clone(), hits[j].clone()));
                }
            }
        }
        for j in 0..texts.len() {
            let mapped = match &plans[j] {
                Plan::Known { runs, hits: known } => {
                    let to = template::runs(texts[j]);
                    remap(known, runs, &to)
                }
                Plan::Follow { leader, runs } => match &plans[*leader] {
                    Plan::Read { key: Some(t) } => remap(&hits[*leader], &t.runs, runs),
                    _ => Vec::new(),
                },
                _ => continue,
            };
            hits[j] = mapped;
        }
        hits
    }

    /// What each model finds in each text, as hits.
    fn read(&self, texts: &[&str]) -> Vec<Vec<Hit>> {
        let mut hits: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
        for loaded in &self.models {
            for (k, found_here) in loaded.model.entities_batch(texts).into_iter().enumerate() {
                for e in found_here {
                    if let Some(hit) = model_hit(&loaded.config, e) {
                        hits[k].push(hit);
                    }
                }
            }
        }
        hits
    }

    fn pattern_hits(&self, text: &str) -> Vec<Hit> {
        self.patterns
            .scan(text)
            .into_iter()
            .map(|h| Hit { start: h.start, end: h.end, entity: h.entity.to_string(), score: h.score, detector: h.recognizer.to_string() })
            .collect()
    }
}

/// A model's entity as a hit: its label mapped, and its score scaled if the label's is low.
fn model_hit(config: &Model, e: ner::Entity) -> Option<Hit> {
    let entity = config.labels.iter().find(|(label, _)| *label == e.label)?.1.clone();
    let mut score = e.score as f64;
    for (label, factor) in &config.low_scores {
        if *label == e.label {
            score *= factor;
        }
    }
    Some(Hit { start: e.start, end: e.end, entity, score, detector: config.name.clone() })
}

/// Detections in a text whose runs are `from`, moved to a text of the same template whose runs
/// are `to`.
fn remap(hits: &[Hit], from: &[(usize, usize)], to: &[(usize, usize)]) -> Vec<Hit> {
    if from.len() != to.len() {
        return Vec::new();
    }
    hits.iter()
        .map(|h| Hit { start: template::map(h.start, from, to, false), end: template::map(h.end, from, to, true), ..h.clone() })
        .collect()
}

/// Merges overlapping detections into one, named for the highest-scoring of them. The spans
/// come from the proved `splice::merge`, which covers every detection.
pub fn merge(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let spans: Vec<(usize, usize)> = hits.iter().map(|h| (h.start, h.end)).collect();
    if hits.is_empty() || !splice::sorted(&spans) {
        return hits;
    }
    let mut out: Vec<Hit> = Vec::new();
    for (start, end) in splice::merge(&spans) {
        let mut best: Option<&Hit> = None;
        for h in &hits {
            if h.start >= start && h.end <= end && best.map_or(true, |b| h.score > b.score) {
                best = Some(h);
            }
        }
        if let Some(b) = best {
            out.push(Hit { start, end, entity: b.entity.clone(), score: b.score, detector: b.detector.clone() });
        }
    }
    out
}

/// The text with each detection replaced by its entity, as `<PERSON>`, by the proved `splice`.
/// The hits are merged, so in order and apart; if they weren't, or cut a character in two, the
/// whole text is redacted, which fails safe.
pub fn redact(text: &str, hits: &[Hit]) -> String {
    let pieces: Vec<(usize, usize, Vec<u8>)> = hits.iter().map(|h| (h.start, h.end, format!("<{}>", h.entity).into_bytes())).collect();
    let bytes = text.as_bytes();
    if !splice::fits(&pieces, bytes.len()) {
        return REDACTED.to_string();
    }
    String::from_utf8(splice::splice(bytes, &pieces)).unwrap_or_else(|_| REDACTED.to_string())
}

/// Runs the name models for every caller: one that finds them idle runs all the texts that
/// callers have queued, its own and theirs, as one batch, and again while more are queued. So
/// concurrent requests share passes over the models' weights, and their threads don't contend.
struct Batcher {
    state: Mutex<Queue>,
    done: Condvar,
}

struct Queue {
    next: u64,
    waiting: Vec<(u64, Vec<String>)>,
    answers: HashMap<u64, Vec<Vec<Hit>>>,
    running: bool,
}

/// The most texts one batch takes, so that one caller's flood doesn't hold the others up long.
const BATCH_TEXTS: usize = 256;

impl Batcher {
    fn new() -> Batcher {
        Batcher { state: Mutex::new(Queue { next: 0, waiting: Vec::new(), answers: HashMap::new(), running: false }), done: Condvar::new() }
    }

    /// `read` of the texts, run with whatever else is queued. A panic aborts the process, as in
    /// all of Rattle, so a batch can't be left half run.
    fn run(&self, texts: Vec<String>, read: &dyn Fn(&[&str]) -> Vec<Vec<Hit>>) -> Vec<Vec<Hit>> {
        let mut queue = self.state.lock().unwrap();
        let id = queue.next;
        queue.next += 1;
        queue.waiting.push((id, texts));
        loop {
            if let Some(answer) = queue.answers.remove(&id) {
                return answer;
            }
            if queue.running {
                queue = self.done.wait(queue).unwrap();
                continue;
            }
            // Take jobs in order, up to a batch, but always at least one.
            let mut taken = 0;
            let mut count = 0;
            while taken < queue.waiting.len() && (taken == 0 || count + queue.waiting[taken].1.len() <= BATCH_TEXTS) {
                count += queue.waiting[taken].1.len();
                taken += 1;
            }
            let jobs: Vec<(u64, Vec<String>)> = queue.waiting.drain(..taken).collect();
            queue.running = true;
            drop(queue);
            let all: Vec<&str> = jobs.iter().flat_map(|(_, texts)| texts.iter().map(|t| t.as_str())).collect();
            let mut found = read(&all).into_iter();
            queue = self.state.lock().unwrap();
            for (job, texts) in &jobs {
                let answer: Vec<Vec<Hit>> = (0..texts.len()).map(|_| found.next().unwrap_or_default()).collect();
                queue.answers.insert(*job, answer);
            }
            queue.running = false;
            self.done.notify_all();
        }
    }
}

/// A cache that forgets the least recently used half when it is full.
struct Cache<V: Clone> {
    capacity: usize,
    clock: u64,
    entries: HashMap<String, (V, u64)>,
}

impl<V: Clone> Cache<V> {
    fn new(capacity: usize) -> Cache<V> {
        Cache { capacity, clock: 0, entries: HashMap::new() }
    }

    fn get(&mut self, text: &str) -> Option<V> {
        self.clock += 1;
        let clock = self.clock;
        match self.entries.get_mut(text) {
            Some(entry) => {
                entry.1 = clock;
                Some(entry.0.clone())
            }
            None => None,
        }
    }

    fn put(&mut self, text: &str, value: V) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() >= self.capacity {
            let mut stamps: Vec<u64> = self.entries.values().map(|e| e.1).collect();
            stamps.sort();
            let cut = stamps[stamps.len() / 2];
            self.entries.retain(|_, e| e.1 > cut);
        }
        self.clock += 1;
        self.entries.insert(text.to_string(), (value, self.clock));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(start: usize, end: usize, entity: &str, score: f64) -> Hit {
        Hit { start, end, entity: entity.to_string(), score, detector: "t".to_string() }
    }

    #[test]
    fn overlapping_hits_merge_under_the_best() {
        let merged = merge(vec![hit(10, 20, "DATE_TIME", 0.6), hit(0, 5, "PERSON", 0.9), hit(12, 25, "US_SSN", 0.85), hit(25, 30, "ZIP", 0.5)]);
        assert_eq!(merged, vec![hit(0, 5, "PERSON", 0.9), hit(10, 25, "US_SSN", 0.85), hit(25, 30, "ZIP", 0.5)]);
    }

    #[test]
    fn redaction_replaces_each_span() {
        let text = "seen: Ada Okafor, MRN 12345678.";
        let hits = [hit(6, 16, "PERSON", 1.0), hit(18, 30, "MRN", 1.0)];
        assert_eq!(redact(text, &hits), "seen: <PERSON>, <MRN>.");
    }

    /// A fake model: one hit per text, as long as the text.
    fn lengths(texts: &[&str]) -> Vec<Vec<Hit>> {
        texts.iter().map(|t| vec![Hit { start: 0, end: t.len(), entity: "PERSON".to_string(), score: 1.0, detector: "fake".to_string() }]).collect()
    }

    #[test]
    fn the_batcher_answers_each_caller() {
        let batcher = Batcher::new();
        std::thread::scope(|scope| {
            let workers: Vec<_> = (1..=8usize)
                .map(|n| {
                    let batcher = &batcher;
                    scope.spawn(move || {
                        for round in 0..50 {
                            let texts: Vec<String> = (0..n + round % 3).map(|k| "x".repeat(n * 10 + k)).collect();
                            let answer = batcher.run(texts.clone(), &lengths);
                            assert_eq!(answer.len(), texts.len());
                            for (text, hits) in texts.iter().zip(&answer) {
                                assert_eq!(hits[0].end, text.len());
                            }
                        }
                    })
                })
                .collect();
            for w in workers {
                w.join().unwrap();
            }
        });
    }

    #[test]
    fn the_cache_forgets_the_oldest() {
        let mut c: Cache<Vec<Hit>> = Cache::new(4);
        for t in ["a", "b", "c", "d"] {
            c.put(t, vec![]);
        }
        assert!(c.get("a").is_some());
        c.put("e", vec![]);
        assert!(c.get("a").is_some() && c.get("e").is_some());
        assert!(c.get("b").is_none());
    }
}

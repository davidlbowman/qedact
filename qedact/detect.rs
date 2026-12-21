//! Detection: the pattern recognizers and the name models over each text, the policy's
//! thresholds, and overlapping detections merged. Results are cached by text, since telemetry
//! repeats itself.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::policy::{Model, Policy};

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
}

struct Loaded {
    config: Model,
    model: ner::Model,
}

pub struct Detector {
    patterns: patterns::Recognizers,
    models: Vec<Loaded>,
    cache: Mutex<Cache>,
}

/// Texts this long or shorter are cached.
const CACHED_TEXT: usize = 2048;

impl Detector {
    /// Loads the policy's models from inside `models_dir`.
    pub fn new(policy: &Policy, models_dir: &str, cache: usize) -> Result<Detector, String> {
        let mut models = Vec::new();
        for config in &policy.models {
            let path = if config.path.starts_with('/') { config.path.clone() } else { format!("{}/{}", models_dir.trim_end_matches('/'), config.path) };
            let model = ner::Model::load(&path).map_err(|e| format!("model {}: {e}", config.name))?;
            models.push(Loaded { config: config.clone(), model });
        }
        Ok(Detector { patterns: patterns::Recognizers::new(), models, cache: Mutex::new(Cache::new(cache)) })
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
            // Names need letters, so only texts with some go to the models, all at once.
            let lettered: Vec<usize> = (0..todo.len()).filter(|j| texts[todo[*j]].chars().any(|c| c.is_alphabetic())).collect();
            if !lettered.is_empty() {
                let batch: Vec<&str> = lettered.iter().map(|j| texts[todo[*j]].as_str()).collect();
                for loaded in &self.models {
                    let entities = loaded.model.entities_batch(&batch);
                    for (k, found_here) in entities.into_iter().enumerate() {
                        for e in found_here {
                            if let Some(hit) = model_hit(&loaded.config, e) {
                                found[lettered[k]].push(hit);
                            }
                        }
                    }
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
        return crate::redact::REDACTED.to_string();
    }
    String::from_utf8(splice::splice(bytes, &pieces)).unwrap_or_else(|_| crate::redact::REDACTED.to_string())
}

/// A cache that forgets the least recently used half when it is full.
struct Cache {
    capacity: usize,
    clock: u64,
    entries: HashMap<String, (Vec<Hit>, u64)>,
}

impl Cache {
    fn new(capacity: usize) -> Cache {
        Cache { capacity, clock: 0, entries: HashMap::new() }
    }

    fn get(&mut self, text: &str) -> Option<Vec<Hit>> {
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

    fn put(&mut self, text: &str, hits: Vec<Hit>) {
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
        self.entries.insert(text.to_string(), (hits, self.clock));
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

    #[test]
    fn the_cache_forgets_the_oldest() {
        let mut c = Cache::new(4);
        for t in ["a", "b", "c", "d"] {
            c.put(t, vec![]);
        }
        assert!(c.get("a").is_some());
        c.put("e", vec![]);
        assert!(c.get("a").is_some() && c.get("e").is_some());
        assert!(c.get("b").is_none());
    }

    #[test]
    fn patterns_alone_find_shapes() {
        let policy = Policy::parse(crate::policy::SHIPPED).unwrap();
        let detector = Detector { patterns: patterns::Recognizers::new(), models: Vec::new(), cache: Mutex::new(Cache::new(10)) };
        let texts = vec!["ssn 536-22-8814 and jane@example.org".to_string(), "ok".to_string()];
        let (hits, stats) = detector.analyze(&texts, &policy);
        let entities: Vec<&str> = hits[0].iter().map(|h| h.entity.as_str()).collect();
        assert!(entities.contains(&"US_SSN") && entities.contains(&"EMAIL_ADDRESS"), "{entities:?}");
        assert!(hits[1].is_empty());
        assert_eq!(stats.analyzed, 1);
        let (_, stats) = detector.analyze(&texts, &policy);
        assert_eq!(stats.cached, 1);
    }
}

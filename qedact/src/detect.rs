//! Finding PHI and PII in text with Presidio's analyzer, over its REST API.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lru::LruCache;
use serde::{Deserialize, Serialize};

use crate::policy::Policy;

/// One detection, as byte offsets into its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub entity: String,
    pub score: f64,
    pub recognizer: String,
}

/// Presidio's analyzer, with a cache of what it found in each text it has seen.
pub struct Detector {
    client: reqwest::Client,
    url: String,
    cache: Mutex<LruCache<String, Arc<Vec<Hit>>>>,
    batch: usize,
}

/// Texts longer than this aren't cached, so the cache's memory stays bounded.
const CACHEABLE: usize = 2048;

#[derive(Serialize)]
struct Request<'a> {
    text: &'a [&'a str],
    language: &'a str,
    score_threshold: f64,
    return_decision_process: bool,
}

#[derive(Deserialize)]
struct Found {
    entity_type: String,
    start: usize,
    end: usize,
    score: f64,
    analysis_explanation: Option<Explanation>,
}

#[derive(Deserialize)]
struct Explanation {
    recognizer: String,
}

impl Detector {
    pub fn new(url: &str, timeout: Duration, cache: usize, batch: usize) -> Self {
        Detector {
            client: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .expect("an HTTP client"),
            url: format!("{}/analyze", url.trim_end_matches('/')),
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(cache.max(1)).expect("at least 1"),
            )),
            batch: batch.max(1),
        }
    }

    /// What Presidio finds in each text, in order. Detections the policy doesn't accept are
    /// dropped, and overlapping ones are merged.
    pub async fn analyze(
        &self,
        texts: &[String],
        policy: &Policy,
    ) -> Result<(Vec<Arc<Vec<Hit>>>, Stats), String> {
        let mut out: Vec<Option<Arc<Vec<Hit>>>> = vec![None; texts.len()];
        let mut stats = Stats::default();
        let mut todo: Vec<usize> = Vec::new();
        {
            let mut cache = self.cache.lock().expect("cache lock");
            for (i, text) in texts.iter().enumerate() {
                if text.chars().count() < policy.min_length {
                    out[i] = Some(Arc::new(Vec::new()));
                } else if let Some(hits) = cache.get(text) {
                    out[i] = Some(hits.clone());
                    stats.cached += 1;
                } else {
                    todo.push(i);
                }
            }
        }

        let started = Instant::now();
        for chunk in todo.chunks(self.batch) {
            let batch: Vec<&str> = chunk.iter().map(|&i| texts[i].as_str()).collect();
            let found = self.request(&batch, policy).await?;
            if found.len() != batch.len() {
                return Err(format!(
                    "Presidio answered {} results for {} texts",
                    found.len(),
                    batch.len()
                ));
            }
            let mut cache = self.cache.lock().expect("cache lock");
            for (&i, found) in chunk.iter().zip(found) {
                let hits = Arc::new(merge(to_bytes(&texts[i], found, policy)));
                if texts[i].len() <= CACHEABLE {
                    cache.put(texts[i].clone(), hits.clone());
                }
                out[i] = Some(hits);
            }
            stats.analyzed += chunk.len();
        }
        stats.elapsed = started.elapsed();
        Ok((
            out.into_iter()
                .map(|h| h.expect("every text answered"))
                .collect(),
            stats,
        ))
    }

    async fn request(&self, batch: &[&str], policy: &Policy) -> Result<Vec<Vec<Found>>, String> {
        let request = Request {
            text: batch,
            language: &policy.language,
            // Per-entity thresholds are applied after; Presidio gets the lowest.
            score_threshold: 0.0,
            return_decision_process: true,
        };
        let response = self
            .client
            .post(&self.url)
            .json(&request)
            .send()
            .await
            .map_err(|e| format!("Presidio: {e}"))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(format!("Presidio: {status}: {}", body.trim()));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Presidio's answer: {e}"))
    }
}

/// Counts for one call of `analyze`.
#[derive(Default, Debug)]
pub struct Stats {
    pub cached: usize,
    pub analyzed: usize,
    pub elapsed: Duration,
}

/// Presidio's offsets count Unicode code points, as Python strings do. Rust's count bytes.
fn to_bytes(text: &str, found: Vec<Found>, policy: &Policy) -> Vec<Hit> {
    let mut starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    starts.push(text.len());
    let byte = |c: usize| starts[c.min(starts.len() - 1)];
    found
        .into_iter()
        .filter(|f| policy.accepts(&f.entity_type, f.score))
        .map(|f| Hit {
            start: byte(f.start),
            end: byte(f.end),
            score: f.score,
            recognizer: f
                .analysis_explanation
                .map_or_else(|| "presidio".to_owned(), |e| e.recognizer),
            entity: f.entity_type,
        })
        .filter(|h| h.start < h.end)
        .collect()
}

/// Merges overlapping detections into one, named for the highest-scoring of them.
fn merge(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut out: Vec<Hit> = Vec::with_capacity(hits.len());
    for hit in hits {
        match out.last_mut() {
            Some(last) if hit.start < last.end => {
                last.end = last.end.max(hit.end);
                if hit.score > last.score {
                    last.score = hit.score;
                    last.entity = hit.entity;
                    last.recognizer = hit.recognizer;
                }
            }
            _ => out.push(hit),
        }
    }
    out
}

/// The text with each detection replaced by its entity, as `<PERSON>`.
pub fn redact(text: &str, hits: &[Hit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for hit in hits {
        out.push_str(&text[at..hit.start]);
        out.push('<');
        out.push_str(&hit.entity);
        out.push('>');
        at = hit.end;
    }
    out.push_str(&text[at..]);
    out
}

/// How many detections of each entity, by recognizer, with the highest score.
pub fn tally(hits: &[Hit]) -> HashMap<(&str, &str), (u64, f64)> {
    let mut out: HashMap<(&str, &str), (u64, f64)> = HashMap::new();
    for h in hits {
        let e = out
            .entry((h.entity.as_str(), h.recognizer.as_str()))
            .or_default();
        e.0 += 1;
        e.1 = e.1.max(h.score);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(start: usize, end: usize, entity: &str, score: f64) -> Hit {
        Hit {
            start,
            end,
            entity: entity.into(),
            score,
            recognizer: "test".into(),
        }
    }

    #[test]
    fn overlapping_detections_merge() {
        let merged = merge(vec![
            hit(10, 20, "PHONE_NUMBER", 0.4),
            hit(0, 5, "PERSON", 0.9),
            hit(12, 25, "US_SSN", 0.85),
        ]);
        assert_eq!(
            merged,
            vec![hit(0, 5, "PERSON", 0.9), hit(10, 25, "US_SSN", 0.85)]
        );
    }

    #[test]
    fn redaction_replaces_each_span() {
        let text = "seen: Ada Okafor, MRN 12345678.";
        let hits = [hit(6, 16, "PERSON", 1.0), hit(18, 30, "MRN", 1.0)];
        assert_eq!(redact(text, &hits), "seen: <PERSON>, <MRN>.");
    }

    #[test]
    fn code_point_offsets_become_byte_offsets() {
        let policy = Policy::parse(include_str!("../../deploy/qedact.toml")).unwrap();
        // "é" is two bytes, one code point.
        let text = "café Ada";
        let found = vec![Found {
            entity_type: "PERSON".into(),
            start: 5,
            end: 8,
            score: 0.9,
            analysis_explanation: None,
        }];
        let hits = to_bytes(text, found, &policy);
        assert_eq!(&text[hits[0].start..hits[0].end], "Ada");
    }
}

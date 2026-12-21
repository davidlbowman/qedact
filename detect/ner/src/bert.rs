//! BERT's encoder with a token classifier on top, as Hugging Face's `BertForTokenClassification`
//! computes it in f32: embeddings, then layers of self-attention and a GELU feed-forward block,
//! each followed by a residual sum and layer norm, then one linear layer to the labels' logits.

use crate::linear::{Linear, Precision};
use crate::parallel::{self, Team};
use crate::safetensors::Tensors;
use std::simd::{cmp::SimdPartialOrd, f32x8, num::SimdFloat, Select, StdFloat};

/// The tokens of a group of sequences that share one team of threads, unless `NER_GROUP_ROWS`
/// says otherwise. Small, so that a big batch runs as many teams of one thread, which never
/// wait for each other: a batch of 32 texts was 1.6 times as fast with 16 as with 128.
const GROUP_ROWS: usize = 16;
/// The most rows a team takes through the model at once, so that its activations stay in cache.
const PASS_ROWS: usize = 512;

/// The most threads in one team, unless `NER_TEAM` says otherwise: past this, waiting at
/// each step costs more than the threads add. Four teams of four were faster than four of
/// eight, on a batch of four texts.
const TEAM: usize = 4;

fn team_limit() -> usize {
    std::env::var("NER_TEAM").ok().and_then(|v| v.trim().parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(TEAM)
}

fn group_rows() -> usize {
    std::env::var("NER_GROUP_ROWS").ok().and_then(|v| v.trim().parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(GROUP_ROWS)
}

/// The model's shape and labels, from `config.json`.
pub struct Config {
    pub hidden: usize,
    pub heads: usize,
    pub layers: usize,
    pub intermediate: usize,
    pub positions: usize,
    pub vocab: usize,
    pub eps: f32,
    /// Each label's name, by its index.
    pub labels: Vec<String>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let value = json::parse(text).map_err(|e| format!("byte {}: {}", e.at, e.reason))?;
        let size = |key: &str| value.get(key).and_then(|v| v.as_u64()).map(|v| v as usize).ok_or(format!("no {key}"));
        let act = value.get("hidden_act").and_then(|v| v.as_str()).unwrap_or("gelu");
        if act != "gelu" {
            return Err(format!("hidden_act {act} isn't gelu"));
        }
        let Some(json::Value::Object(names)) = value.get("id2label") else {
            return Err("no id2label".to_string());
        };
        let mut labels = vec![String::new(); names.len()];
        for (index, name) in names {
            let i: usize = index.parse().map_err(|_| format!("label index {index}"))?;
            let slot = labels.get_mut(i).ok_or(format!("label index {index}"))?;
            *slot = name.as_str().ok_or("a label isn't text")?.to_string();
        }
        let config = Config {
            hidden: size("hidden_size")?,
            heads: size("num_attention_heads")?,
            layers: size("num_hidden_layers")?,
            intermediate: size("intermediate_size")?,
            positions: size("max_position_embeddings")?,
            vocab: size("vocab_size")?,
            eps: value.get("layer_norm_eps").and_then(|v| v.as_f64()).unwrap_or(1e-12) as f32,
            labels,
        };
        if config.heads == 0 || config.hidden % config.heads != 0 || (config.hidden / config.heads) % 16 != 0 {
            return Err("each head's size must be a multiple of 16".to_string());
        }
        Ok(config)
    }
}

pub struct Bert {
    config: Config,
    /// Rows of `hidden`: one per vocabulary entry, and one per position.
    words: Vec<f32>,
    positions: Vec<f32>,
    /// The embedding of token type 0, the only one used.
    kind: Vec<f32>,
    norm: Norm,
    layers: Vec<Layer>,
    classifier: Linear,
    gelu: Gelu,
}

struct Layer {
    /// For each head in turn, its queries, keys and values.
    qkv: Linear,
    attention_out: Linear,
    attention_norm: Norm,
    up: Linear,
    down: Linear,
    norm: Norm,
}

struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Bert {
    pub fn load(tensors: &Tensors, config: Config, threads: usize, precision: Precision) -> Result<Bert, String> {
        let (h, inner) = (config.hidden, config.intermediate);
        let get = |name: &str, shape: &[usize]| tensors.floats(name, shape);
        let norm = |prefix: &str| -> Result<Norm, String> {
            Ok(Norm { weight: get(&format!("{prefix}.weight"), &[h])?, bias: get(&format!("{prefix}.bias"), &[h])? })
        };
        let linear = |prefix: &str, outputs: usize, inputs: usize| -> Result<Linear, String> {
            let weight = get(&format!("{prefix}.weight"), &[outputs, inputs])?;
            Ok(Linear::with_precision(&weight, &get(&format!("{prefix}.bias"), &[outputs])?, outputs, inputs, precision))
        };
        let layers = parallel::map(config.layers, threads, &|n| -> Result<Layer, String> {
            let at = format!("bert.encoder.layer.{n}");
            let mut parts = Vec::new();
            for part in ["query", "key", "value"] {
                parts.push((get(&format!("{at}.attention.self.{part}.weight"), &[h, h])?, get(&format!("{at}.attention.self.{part}.bias"), &[h])?));
            }
            // Each head's queries, keys and values side by side, so a head's columns are together.
            let d = h / config.heads;
            let (mut weight, mut bias) = (Vec::with_capacity(3 * h * h), Vec::with_capacity(3 * h));
            for head in 0..config.heads {
                for (w, b) in &parts {
                    weight.extend_from_slice(&w[head * d * h..(head + 1) * d * h]);
                    bias.extend_from_slice(&b[head * d..(head + 1) * d]);
                }
            }
            Ok(Layer {
                qkv: Linear::with_precision(&weight, &bias, 3 * h, h, precision),
                attention_out: linear(&format!("{at}.attention.output.dense"), h, h)?,
                attention_norm: norm(&format!("{at}.attention.output.LayerNorm"))?,
                up: linear(&format!("{at}.intermediate.dense"), inner, h)?,
                down: linear(&format!("{at}.output.dense"), h, inner)?,
                norm: norm(&format!("{at}.output.LayerNorm"))?,
            })
        });
        let kinds = get("bert.embeddings.token_type_embeddings.weight", &[2, h])
            .or_else(|_| get("bert.embeddings.token_type_embeddings.weight", &[1, h]))?;
        Ok(Bert {
            words: get("bert.embeddings.word_embeddings.weight", &[config.vocab, h])?,
            positions: get("bert.embeddings.position_embeddings.weight", &[config.positions, h])?,
            kind: kinds[..h].to_vec(),
            norm: norm("bert.embeddings.LayerNorm")?,
            layers: layers.into_iter().collect::<Result<_, _>>()?,
            classifier: Linear::new(&get("classifier.weight", &[config.labels.len(), h])?, &get("classifier.bias", &[config.labels.len()])?, config.labels.len(), h),
            gelu: Gelu::new(),
            config,
        })
    }

    pub fn labels(&self) -> &[String] {
        &self.config.labels
    }

    /// The longest sequence it takes, with `[CLS]` and `[SEP]`.
    pub fn positions(&self) -> usize {
        self.config.positions
    }

    /// For each sequence of ids, its tokens' logits: `labels` values per token. Each sequence
    /// is computed as if it ran alone. The sequences are split into groups of about
    /// `GROUP_ROWS` tokens, as many as there are threads at most, and each group's team of
    /// threads splits each step: every weight is read once per group.
    pub fn logits(&self, sequences: &[Vec<u32>], threads: usize) -> Vec<Vec<f32>> {
        let threads = threads.max(1);
        let total: usize = sequences.iter().map(|s| s.len()).sum();
        let count = (total / group_rows()).max(threads.div_ceil(team_limit())).clamp(1, threads).min(sequences.len().max(1));
        // Longest first, each to the group with the fewest tokens so far.
        let mut order: Vec<usize> = (0..sequences.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(sequences[i].len()));
        let mut groups = vec![(0, Vec::new()); count];
        for i in order {
            let lightest = (0..count).min_by_key(|&g| groups[g].0).unwrap_or(0);
            groups[lightest].0 += sequences[i].len();
            groups[lightest].1.push(i);
        }
        let done = parallel::map(count, count, &|g| {
            let size = (threads / count + if g < threads % count { 1 } else { 0 }).clamp(1, team_limit());
            let mut logits = Vec::new();
            let mut pass: Vec<Vec<u32>> = Vec::new();
            for &i in &groups[g].1 {
                if pass.iter().map(|s| s.len()).sum::<usize>() + sequences[i].len() > PASS_ROWS && !pass.is_empty() {
                    logits.extend(self.together(&pass, size));
                    pass.clear();
                }
                pass.push(sequences[i].clone());
            }
            logits.extend(self.together(&pass, size));
            logits
        });
        let mut out = vec![Vec::new(); sequences.len()];
        for (group, logits) in groups.iter().zip(done) {
            for (&i, l) in group.1.iter().zip(logits) {
                out[i] = l;
            }
        }
        out
    }

    /// The logits of `sequences`, by one pass of a team of `size` threads.
    fn together(&self, sequences: &[Vec<u32>], size: usize) -> Vec<Vec<f32>> {
        let mut spans = Vec::with_capacity(sequences.len());
        let mut rows = Vec::new();
        for sequence in sequences {
            spans.push((rows.len(), sequence.len()));
            for (position, &id) in sequence.iter().enumerate() {
                rows.push(((id as usize).min(self.config.vocab - 1), position.min(self.config.positions - 1)));
            }
        }
        let total = rows.len();
        let h = self.config.hidden;
        // No more members than there are tiles of rows times panels of the narrowest layer.
        let size = size.min((total.div_ceil(6) * (h / 16)).max(1));
        let x = parallel::team(size, &|team: &Team| {
            // Each member embeds every row, which costs less than waiting for the others.
            let mut x = Vec::with_capacity(total * h);
            for &(id, position) in &rows {
                let (word, place) = (&self.words[id * h..(id + 1) * h], &self.positions[position * h..(position + 1) * h]);
                x.extend((0..h).map(|i| (word[i] + self.kind[i]) + place[i]));
            }
            for row in x.chunks_mut(h) {
                self.norm.apply(row, self.config.eps);
            }
            for layer in &self.layers {
                x = self.layer(layer, &x, &spans, team);
            }
            x
        });
        let logits = self.classifier.apply(&x, total);
        let labels = self.config.labels.len();
        spans.iter().map(|&(start, len)| logits[start * labels..(start + len) * labels].to_vec()).collect()
    }

    fn layer(&self, layer: &Layer, x: &[f32], spans: &[(usize, usize)], team: &Team) -> Vec<f32> {
        let total = x.len() / self.config.hidden;
        let qkv = team.gather(|me, n| layer.qkv.part(x, total, me, n, &|_| {}), |parts| layer.qkv.join(parts, total));
        let context = team.gather(|me, n| self.attention(&qkv, spans, me, n), |parts| self.context(parts, spans, total));
        let a = self.dense_add_norm(team, &layer.attention_out, &context, x, &layer.attention_norm);
        let inner = team.gather(|me, n| layer.up.part(&a, total, me, n, &|part| self.gelu.apply(part)), |parts| layer.up.join(parts, total));
        self.dense_add_norm(team, &layer.down, &inner, &a, &layer.norm)
    }

    /// `norm(dense(input) + residual)`. Each member sums and normalizes every row.
    fn dense_add_norm(&self, team: &Team, dense: &Linear, input: &[f32], residual: &[f32], norm: &Norm) -> Vec<f32> {
        let h = self.config.hidden;
        let total = residual.len() / h;
        let mut y = team.gather(|me, n| dense.part(input, total, me, n, &|_| {}), |parts| dense.join(parts, total));
        for (row, before) in y.chunks_mut(h).zip(residual.chunks(h)) {
            for (value, b) in row.iter_mut().zip(before) {
                *value += b;
            }
            norm.apply(row, self.config.eps);
        }
        y
    }

    /// Member `me` of `n`'s part of self-attention: its share of the pairs of a head and a
    /// sequence, which go by head and then by sequence.
    fn attention(&self, qkv: &[f32], spans: &[(usize, usize)], me: usize, n: usize) -> Vec<f32> {
        let d = self.config.hidden / self.config.heads;
        let width = 3 * self.config.hidden;
        let mut part = Vec::new();
        if spans.is_empty() {
            return part;
        }
        for item in parallel::share(self.config.heads * spans.len(), me, n) {
            let (head, span) = (item / spans.len(), spans[item % spans.len()]);
            part.extend(head_attention(qkv, width, head * 3 * d, d, span));
        }
        part
    }

    /// The members' parts of self-attention as rows of `hidden`.
    fn context(&self, parts: &[&[f32]], spans: &[(usize, usize)], total: usize) -> Vec<f32> {
        let (h, d) = (self.config.hidden, self.config.hidden / self.config.heads);
        let mut context = vec![0.0f32; total * h];
        if spans.is_empty() {
            return context;
        }
        for (me, part) in parts.iter().enumerate() {
            let mut at = 0;
            for item in parallel::share(self.config.heads * spans.len(), me, parts.len()) {
                let (head, (start, len)) = (item / spans.len(), spans[item % spans.len()]);
                for i in 0..len {
                    let row = (start + i) * h + head * d;
                    context[row..row + d].copy_from_slice(&part[at..at + d]);
                    at += d;
                }
            }
        }
        context
    }
}

/// One head's attention over the rows `start..start + len` of `qkv`, whose rows are `width`
/// long and hold the head's queries, keys and values, `d` each, from column `column`.
fn head_attention(qkv: &[f32], width: usize, column: usize, d: usize, (start, len): (usize, usize)) -> Vec<f32> {
    let at = |row: usize, part: usize| {
        let from = (start + row) * width + column + part * d;
        &qkv[from..from + d]
    };
    let scale = 1.0 / (d as f32).sqrt();
    let mut scores = vec![0.0f32; len];
    let mut out = vec![0.0f32; len * d];
    for i in 0..len {
        let query = at(i, 0);
        for j in 0..len {
            scores[j] = dot(query, at(j, 1)) * scale;
        }
        softmax(&mut scores);
        let row = &mut out[i * d..(i + 1) * d];
        for j in 0..len {
            let p = f32x8::splat(scores[j]);
            let value = at(j, 2);
            for c in (0..d).step_by(8) {
                let sum = p.mul_add(f32x8::from_slice(&value[c..c + 8]), f32x8::from_slice(&row[c..c + 8]));
                sum.copy_to_slice(&mut row[c..c + 8]);
            }
        }
    }
    out
}

/// The dot product of two slices whose length is a multiple of 8.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = f32x8::splat(0.0);
    for c in (0..a.len()).step_by(8) {
        sum = f32x8::from_slice(&a[c..c + 8]).mul_add(f32x8::from_slice(&b[c..c + 8]), sum);
    }
    sum.reduce_sum()
}

pub fn softmax(values: &mut [f32]) {
    let max = values.iter().fold(f32::NEG_INFINITY, |m, &v| m.max(v));
    let mut sum = 0.0f32;
    for v in values.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    for v in values.iter_mut() {
        *v /= sum;
    }
}

impl Norm {
    /// Layer norm of one row: zero mean and unit variance, then scaled and shifted.
    fn apply(&self, row: &mut [f32], eps: f32) {
        let n = row.len() as f64;
        let mean = row.iter().map(|&v| v as f64).sum::<f64>() / n;
        let variance = row.iter().map(|&v| (v as f64 - mean) * (v as f64 - mean)).sum::<f64>() / n;
        let scale = 1.0 / (variance + eps as f64).sqrt();
        for i in 0..row.len() {
            row[i] = ((row[i] as f64 - mean) * scale) as f32 * self.weight[i] + self.bias[i];
        }
    }
}

/// GELU with the exact error function, `x Φ(x)`, where `Φ(x) = erfc(-x/√2) / 2`. The
/// complementary error function comes from Numerical Recipes' Chebyshev fit,
/// `t exp(-z² + P(t))` with `t = 1 / (1 + z/2)`, whose relative error is below 1.2e-7 for every
/// `z ≥ 0`, computed eight lanes at a time.
struct Gelu;

/// The fit's coefficients, from the constant term up.
const ERFC: [f32; 10] = [-1.26551223, 1.00002368, 0.37409196, 0.09678418, -0.18628806, 0.27886807, -1.13520398, 1.48851587, -0.82215223, 0.17087277];

impl Gelu {
    fn new() -> Gelu {
        Gelu
    }

    fn apply(&self, values: &mut [f32]) {
        let whole = values.len() / 8 * 8;
        let mut i = 0;
        while i < whole {
            gelu8(f32x8::from_slice(&values[i..i + 8])).copy_to_slice(&mut values[i..i + 8]);
            i += 8;
        }
        if whole < values.len() {
            let mut rest = [0.0f32; 8];
            let n = values.len() - whole;
            rest[..n].copy_from_slice(&values[whole..]);
            let mut out = [0.0f32; 8];
            gelu8(f32x8::from_array(rest)).copy_to_slice(&mut out);
            values[whole..].copy_from_slice(&out[..n]);
        }
    }
}

fn gelu8(x: f32x8) -> f32x8 {
    let z = x.abs() * f32x8::splat(std::f32::consts::FRAC_1_SQRT_2);
    let one = f32x8::splat(1.0);
    let t = one / (one + f32x8::splat(0.5) * z);
    let mut p = f32x8::splat(ERFC[9]);
    for k in (0..9).rev() {
        p = p.mul_add(t, f32x8::splat(ERFC[k]));
    }
    // erfc(|x|/√2), and Φ(x) from it: half of it below zero, and one less half above.
    let e = t * (p - z * z).exp();
    let half = f32x8::splat(0.5) * e;
    let phi = x.simd_ge(f32x8::splat(0.0)).select(one - half, half);
    x * phi
}

/// The error function, from its series `2/√π e^(-x²) Σ 2ⁿ x^(2n+1) / (1·3·…·(2n+1))`, whose
/// terms are all positive; for |x| ≤ 6 that is exact to f64's precision.
fn erf(x: f64) -> f64 {
    let a = x.abs();
    let (mut term, mut sum, mut n) = (a, a, 0.0);
    while term > sum * 1e-17 {
        n += 1.0;
        term *= 2.0 * a * a / (2.0 * n + 1.0);
        sum += term;
    }
    let value = std::f64::consts::FRAC_2_SQRT_PI * (-a * a).exp() * sum;
    if x < 0.0 { -value } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_function() {
        // Values from Abramowitz and Stegun, table 7.1.
        assert!((erf(0.5) - 0.520499877813047).abs() < 1e-15);
        assert!((erf(-1.0) + 0.842700792949715).abs() < 1e-15);
        assert!((erf(2.0) - 0.995322265018953).abs() < 1e-15);
        let gelu = Gelu::new();
        for k in 0..4000 {
            let x = -14.0 + k as f64 * 0.007;
            let exact = 0.5 * x * (1.0 + erf(x * std::f64::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0));
            // The series is exact for |x/√2| ≤ 6; past 8, GELU is x or 0 to f32's precision.
            let exact = if x < -8.0 { 0.0 } else if x > 8.0 { x } else { exact };
            let mut v = [x as f32; 3];
            gelu.apply(&mut v);
            assert!((v[2] as f64 - exact).abs() < 3e-7 * x.abs().max(1.0), "{x}: {} vs {exact}", v[2]);
        }
        let mut values = [0.0f32, 1.0, -1.0, 3.0, -10.0];
        gelu.apply(&mut values);
        let expected = [0.0, 0.8413447, -0.15865526, 2.9959502, 0.0];
        for (a, b) in values.iter().zip(expected) {
            assert!((a - b).abs() < 1e-6, "{a} vs {b}");
        }
    }

    #[test]
    fn layer_norm() {
        let norm = Norm { weight: vec![2.0, 2.0], bias: vec![1.0, 1.0] };
        let mut row = [3.0f32, 5.0];
        norm.apply(&mut row, 1e-12);
        assert!((row[0] + 1.0).abs() < 1e-6 && (row[1] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn softmax_sums_to_one() {
        let mut values = [1.0f32, 2.0, 3.0];
        softmax(&mut values);
        assert!((values.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!((values[2] - 0.66524096).abs() < 1e-6);
    }

    #[test]
    fn reads_a_config() {
        let text = r#"{"hidden_size": 16, "num_attention_heads": 1, "num_hidden_layers": 1,
            "intermediate_size": 32, "max_position_embeddings": 8, "vocab_size": 10,
            "hidden_act": "gelu", "layer_norm_eps": 1e-12, "id2label": {"1": "B-PER", "0": "O"}}"#;
        let config = Config::parse(text).unwrap();
        assert_eq!(config.labels, vec!["O".to_string(), "B-PER".to_string()]);
        assert_eq!((config.hidden, config.heads, config.positions), (16, 1, 8));
        assert!(Config::parse(&text.replace("\"gelu\"", "\"relu\"")).is_err());
        assert!(Config::parse(&text.replace("\"num_attention_heads\": 1", "\"num_attention_heads\": 2")).is_err());
    }
}

use crate::matrix::{add_in_place, for_each_row_block, multiply, transpose, PackedColumns};
use crate::weights::{Dense, Norm, Weights};
use ner::tile::LANES;
use std::collections::HashMap;
use std::ops::Range;
use std::simd::{f32x8, num::SimdFloat, StdFloat};

pub const IGNORED_LABEL: i32 = -1;

pub struct Sequence {
    pub ids: Vec<u32>,
    pub labels: Vec<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub loss: f64,
    pub labeled_tokens: usize,
    pub correct_tokens: usize,
}

impl Tally {
    pub fn add(&mut self, other: Tally) {
        self.loss += other.loss;
        self.labeled_tokens += other.labeled_tokens;
        self.correct_tokens += other.correct_tokens;
    }

    pub fn mean_loss(&self) -> f64 {
        self.loss / self.labeled_tokens.max(1) as f64
    }

    pub fn accuracy(&self) -> f64 {
        self.correct_tokens as f64 / self.labeled_tokens.max(1) as f64
    }
}

#[derive(Clone, Copy)]
struct Span {
    start: usize,
    length: usize,
    probabilities_start: usize,
}

struct Rows {
    positions: Vec<(usize, usize)>,
    labels: Vec<i32>,
    spans: Vec<Span>,
}

struct Normalized {
    output: Vec<f32>,
    normalized: Vec<f32>,
    inverse_deviations: Vec<f32>,
}

struct LayerCache {
    query: Vec<f32>,
    key: Vec<f32>,
    value: Vec<f32>,
    probabilities: Vec<f32>,
    context: Vec<f32>,
    attention: Normalized,
    intermediate: Vec<f32>,
    activated: Vec<f32>,
    output: Normalized,
}

struct Forward {
    embedding: Normalized,
    layers: Vec<LayerCache>,
    logits: Vec<f32>,
}

impl Forward {
    fn layer_input(&self, index: usize) -> &[f32] {
        if index == 0 { &self.embedding.output } else { &self.layers[index - 1].output.output }
    }

    fn final_hidden(&self) -> &[f32] {
        self.layer_input(self.layers.len())
    }
}

pub struct PackedWeights {
    by_weight_start: HashMap<usize, PackedDense>,
}

struct PackedDense {
    forward: PackedColumns,
    backward: PackedColumns,
}

impl PackedWeights {
    pub fn new(weights: &Weights, threads: usize) -> PackedWeights {
        let layout = &weights.layout;
        let layer_denses = layout.layers.iter().flat_map(|layer| [&layer.query, &layer.key, &layer.value, &layer.attention_output, &layer.intermediate, &layer.output]);
        let by_weight_start = layer_denses
            .chain([&layout.classifier])
            .map(|dense| {
                let weight = &weights.parameters[dense.weight.clone()];
                let forward = PackedColumns::from_transposed(weight, dense.outputs, dense.inputs, threads);
                let backward = PackedColumns::from_row_major(weight, dense.outputs, dense.inputs, threads);
                (dense.weight.start, PackedDense { forward, backward })
            })
            .collect();
        PackedWeights { by_weight_start }
    }

    fn of(&self, dense: &Dense) -> &PackedDense {
        &self.by_weight_start[&dense.weight.start]
    }
}

pub struct Network<'weights> {
    weights: &'weights Weights,
    packed: &'weights PackedWeights,
    threads: usize,
}

impl<'weights> Network<'weights> {
    pub fn new(weights: &'weights Weights, packed: &'weights PackedWeights, threads: usize) -> Network<'weights> {
        Network { weights, packed, threads: threads.max(1) }
    }

    fn parameters(&self, range: &Range<usize>) -> &'weights [f32] {
        &self.weights.parameters[range.clone()]
    }

    pub fn logits(&self, sequences: &[&Sequence]) -> Vec<Vec<f32>> {
        let rows = self.rows(sequences);
        let forward = self.forward(&rows);
        let label_count = self.weights.layout.label_count;
        rows.spans.iter().map(|span| forward.logits[span.start * label_count..(span.start + span.length) * label_count].to_vec()).collect()
    }

    pub fn tally(&self, sequences: &[&Sequence]) -> Tally {
        let rows = self.rows(sequences);
        let forward = self.forward(&rows);
        self.loss(&rows, &forward.logits, 1.0).0
    }

    pub fn accumulate_gradients(&self, sequences: &[&Sequence], token_weight: f32, gradients: &mut [f32]) -> Tally {
        let rows = self.rows(sequences);
        let forward = self.forward(&rows);
        let (tally, logit_gradients) = self.loss(&rows, &forward.logits, token_weight);
        self.backward(&rows, &forward, &logit_gradients, gradients);
        tally
    }

    fn rows(&self, sequences: &[&Sequence]) -> Rows {
        let layout = &self.weights.layout;
        let mut rows = Rows { positions: Vec::new(), labels: Vec::new(), spans: Vec::new() };
        let mut probabilities_start = 0;
        for sequence in sequences {
            let length = sequence.ids.len().min(layout.max_positions);
            rows.spans.push(Span { start: rows.positions.len(), length, probabilities_start });
            probabilities_start += layout.attention_heads * length * length;
            for position in 0..length {
                rows.positions.push(((sequence.ids[position] as usize).min(layout.vocabulary_size - 1), position));
                rows.labels.push(sequence.labels.get(position).copied().unwrap_or(IGNORED_LABEL));
            }
        }
        rows
    }

    fn forward(&self, rows: &Rows) -> Forward {
        let layout = &self.weights.layout;
        let hidden = layout.hidden_size;
        let total = rows.positions.len();
        let position_embeddings = self.parameters(&layout.position_embeddings);
        let token_type = &self.parameters(&layout.token_type_embeddings)[..hidden];
        let mut embedded = Vec::with_capacity(total * hidden);
        for &(id, position) in &rows.positions {
            let word = &self.weights.word_embeddings[id * hidden..(id + 1) * hidden];
            let place = &position_embeddings[position * hidden..(position + 1) * hidden];
            embedded.extend((0..hidden).map(|dimension| (word[dimension] + token_type[dimension]) + place[dimension]));
        }
        let embedding = self.layer_norm(&embedded, &layout.embedding_norm);
        let mut forward = Forward { embedding, layers: Vec::with_capacity(layout.layers.len()), logits: Vec::new() };
        for index in 0..layout.layers.len() {
            let cache = self.layer_forward(index, forward.layer_input(index), rows);
            forward.layers.push(cache);
        }
        forward.logits = self.dense(forward.final_hidden(), total, &layout.classifier);
        forward
    }

    fn layer_forward(&self, index: usize, input: &[f32], rows: &Rows) -> LayerCache {
        let layer = &self.weights.layout.layers[index];
        let total = rows.positions.len();
        let query = self.dense(input, total, &layer.query);
        let key = self.dense(input, total, &layer.key);
        let value = self.dense(input, total, &layer.value);
        let (context, probabilities) = self.attention(&query, &key, &value, rows);
        let mut attention_sum = self.dense(&context, total, &layer.attention_output);
        add_in_place(&mut attention_sum, input);
        let attention = self.layer_norm(&attention_sum, &layer.attention_norm);
        let intermediate = self.dense(&attention.output, total, &layer.intermediate);
        let mut activated = intermediate.clone();
        for_each_row_block(&mut activated, layer.intermediate.outputs, self.threads, |_, block| ner::gelu(block));
        let mut output_sum = self.dense(&activated, total, &layer.output);
        add_in_place(&mut output_sum, &attention.output);
        let output = self.layer_norm(&output_sum, &layer.output_norm);
        LayerCache { query, key, value, probabilities, context, attention, intermediate, activated, output }
    }

    fn dense(&self, input: &[f32], rows: usize, dense: &Dense) -> Vec<f32> {
        let mut output = vec![0.0f32; rows * dense.outputs];
        multiply(input, rows, &self.packed.of(dense).forward, &mut output, false, self.threads);
        let bias = self.parameters(&dense.bias);
        for_each_row_block(&mut output, dense.outputs, self.threads, |_, block| {
            for row in block.chunks_mut(bias.len()) {
                add_in_place(row, bias);
            }
        });
        output
    }

    fn dense_backward(&self, input: &[f32], output_gradient: &[f32], rows: usize, dense: &Dense, gradients: &mut [f32]) -> Vec<f32> {
        let transposed_gradient = transpose(output_gradient, rows, dense.outputs, self.threads);
        multiply(&transposed_gradient, dense.outputs, &PackedColumns::from_row_major(input, rows, dense.inputs, self.threads), &mut gradients[dense.weight.clone()], true, self.threads);
        let bias_gradient = &mut gradients[dense.bias.clone()];
        for row in output_gradient.chunks(dense.outputs) {
            add_in_place(bias_gradient, row);
        }
        let mut input_gradient = vec![0.0f32; rows * dense.inputs];
        multiply(output_gradient, rows, &self.packed.of(dense).backward, &mut input_gradient, false, self.threads);
        input_gradient
    }

    fn layer_norm(&self, input: &[f32], norm: &Norm) -> Normalized {
        let hidden = self.weights.layout.hidden_size;
        let rows = input.len() / hidden;
        let (weight, bias) = (self.parameters(&norm.weight), self.parameters(&norm.bias));
        let epsilon = self.weights.layout.layer_norm_epsilon as f64;
        let mut normalized = Normalized { output: vec![0.0; input.len()], normalized: input.to_vec(), inverse_deviations: vec![0.0; rows] };
        let rows_per_thread = rows.div_ceil(self.threads.clamp(1, rows.max(1))).max(1);
        std::thread::scope(|scope| {
            let blocks = normalized
                .normalized
                .chunks_mut(rows_per_thread * hidden)
                .zip(normalized.output.chunks_mut(rows_per_thread * hidden))
                .zip(normalized.inverse_deviations.chunks_mut(rows_per_thread));
            for ((normalized_block, output_block), inverse_block) in blocks {
                scope.spawn(move || {
                    let rows = normalized_block.chunks_mut(hidden).zip(output_block.chunks_mut(hidden)).zip(inverse_block.iter_mut());
                    for ((row, output_row), inverse_deviation) in rows {
                        let count = row.len() as f64;
                        let mean = row.iter().map(|&value| value as f64).sum::<f64>() / count;
                        let variance = row.iter().map(|&value| (value as f64 - mean) * (value as f64 - mean)).sum::<f64>() / count;
                        let scale = 1.0 / (variance + epsilon).sqrt();
                        for dimension in 0..row.len() {
                            row[dimension] = ((row[dimension] as f64 - mean) * scale) as f32;
                            output_row[dimension] = row[dimension] * weight[dimension] + bias[dimension];
                        }
                        *inverse_deviation = scale as f32;
                    }
                });
            }
        });
        normalized
    }

    fn layer_norm_backward(&self, normalized: &Normalized, output_gradient: &[f32], norm: &Norm, gradients: &mut [f32]) -> Vec<f32> {
        let hidden = self.weights.layout.hidden_size;
        let weight = self.parameters(&norm.weight);
        let mut input_gradient = output_gradient.to_vec();
        let mut weight_gradient = vec![0.0f32; hidden];
        let mut bias_gradient = vec![0.0f32; hidden];
        for (row, gradient_row) in normalized.normalized.chunks(hidden).zip(output_gradient.chunks(hidden)) {
            for dimension in 0..hidden {
                weight_gradient[dimension] += gradient_row[dimension] * row[dimension];
                bias_gradient[dimension] += gradient_row[dimension];
            }
        }
        add_in_place(&mut gradients[norm.weight.clone()], &weight_gradient);
        add_in_place(&mut gradients[norm.bias.clone()], &bias_gradient);
        let normalized_rows = &normalized.normalized;
        let inverse_deviations = &normalized.inverse_deviations;
        for_each_row_block(&mut input_gradient, hidden, self.threads, |first_row, block| {
            for (offset, gradient_row) in block.chunks_mut(hidden).enumerate() {
                let row_index = first_row + offset;
                let row = &normalized_rows[row_index * hidden..(row_index + 1) * hidden];
                let mut normalized_gradient_mean = 0.0f64;
                let mut correlation_mean = 0.0f64;
                for dimension in 0..hidden {
                    let normalized_gradient = (gradient_row[dimension] * weight[dimension]) as f64;
                    normalized_gradient_mean += normalized_gradient;
                    correlation_mean += normalized_gradient * row[dimension] as f64;
                }
                normalized_gradient_mean /= hidden as f64;
                correlation_mean /= hidden as f64;
                let inverse_deviation = inverse_deviations[row_index] as f64;
                for dimension in 0..hidden {
                    let normalized_gradient = (gradient_row[dimension] * weight[dimension]) as f64;
                    gradient_row[dimension] = (inverse_deviation * (normalized_gradient - normalized_gradient_mean - row[dimension] as f64 * correlation_mean)) as f32;
                }
            }
        });
        input_gradient
    }

    fn attention(&self, query: &[f32], key: &[f32], value: &[f32], rows: &Rows) -> (Vec<f32>, Vec<f32>) {
        let layout = &self.weights.layout;
        let (hidden, heads, head_size) = (layout.hidden_size, layout.attention_heads, layout.head_size());
        let scale = 1.0 / (head_size as f32).sqrt();
        let total = rows.positions.len();
        let probability_count = rows.spans.last().map_or(0, |span| span.probabilities_start + heads * span.length * span.length);
        let mut context = vec![0.0f32; total * hidden];
        let mut probabilities = vec![0.0f32; probability_count];
        let (mut context_rest, mut probabilities_rest) = (&mut context[..], &mut probabilities[..]);
        let mut tasks = Vec::with_capacity(rows.spans.len());
        for span in &rows.spans {
            let context_rows = split_off_front(&mut context_rest, span.length * hidden);
            tasks.push((*span, context_rows, split_off_front(&mut probabilities_rest, heads * span.length * span.length)));
        }
        self.run_tasks(tasks, &|(span, context_rows, span_probabilities)| {
            let length = span.length;
            for head in 0..heads {
                let head_probabilities = &mut span_probabilities[head * length * length..(head + 1) * length * length];
                for query_token in 0..length {
                    let scores = &mut head_probabilities[query_token * length..(query_token + 1) * length];
                    for key_token in 0..length {
                        scores[key_token] = dot(head_vector(query, span.start + query_token, hidden, head, head_size), head_vector(key, span.start + key_token, hidden, head, head_size)) * scale;
                    }
                    ner::softmax(scores);
                    let context_row = &mut context_rows[query_token * hidden + head * head_size..query_token * hidden + (head + 1) * head_size];
                    for key_token in 0..length {
                        add_scaled(context_row, head_vector(value, span.start + key_token, hidden, head, head_size), scores[key_token]);
                    }
                }
            }
        });
        (context, probabilities)
    }

    fn attention_backward(&self, cache: &LayerCache, context_gradient: &[f32], rows: &Rows) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let layout = &self.weights.layout;
        let (hidden, heads, head_size) = (layout.hidden_size, layout.attention_heads, layout.head_size());
        let scale = 1.0 / (head_size as f32).sqrt();
        let total = rows.positions.len();
        let mut query_gradient = vec![0.0f32; total * hidden];
        let mut key_gradient = vec![0.0f32; total * hidden];
        let mut value_gradient = vec![0.0f32; total * hidden];
        let mut tasks = Vec::with_capacity(rows.spans.len());
        let (mut query_rest, mut key_rest, mut value_rest) = (&mut query_gradient[..], &mut key_gradient[..], &mut value_gradient[..]);
        for span in &rows.spans {
            let length = span.length * hidden;
            tasks.push((*span, split_off_front(&mut query_rest, length), split_off_front(&mut key_rest, length), split_off_front(&mut value_rest, length)));
        }
        let (query, key, value, probabilities) = (&cache.query, &cache.key, &cache.value, &cache.probabilities);
        self.run_tasks(tasks, &|(span, query_rows, key_rows, value_rows)| {
            let length = span.length;
            let mut probability_gradients = vec![0.0f32; length];
            for head in 0..heads {
                let columns = head * head_size..(head + 1) * head_size;
                let head_probabilities = &probabilities[span.probabilities_start + head * length * length..span.probabilities_start + (head + 1) * length * length];
                for query_token in 0..length {
                    let row_probabilities = &head_probabilities[query_token * length..(query_token + 1) * length];
                    let upstream = head_vector(context_gradient, span.start + query_token, hidden, head, head_size);
                    let mut weighted_sum = 0.0f32;
                    for key_token in 0..length {
                        probability_gradients[key_token] = dot(upstream, head_vector(value, span.start + key_token, hidden, head, head_size));
                        weighted_sum += probability_gradients[key_token] * row_probabilities[key_token];
                        add_scaled(&mut value_rows[key_token * hidden + columns.start..key_token * hidden + columns.end], upstream, row_probabilities[key_token]);
                    }
                    let query_row = head_vector(query, span.start + query_token, hidden, head, head_size);
                    for key_token in 0..length {
                        let score_gradient = row_probabilities[key_token] * (probability_gradients[key_token] - weighted_sum) * scale;
                        add_scaled(&mut query_rows[query_token * hidden + columns.start..query_token * hidden + columns.end], head_vector(key, span.start + key_token, hidden, head, head_size), score_gradient);
                        add_scaled(&mut key_rows[key_token * hidden + columns.start..key_token * hidden + columns.end], query_row, score_gradient);
                    }
                }
            }
        });
        (query_gradient, key_gradient, value_gradient)
    }

    fn run_tasks<Task: Send, Work: Fn(Task) + Sync>(&self, tasks: Vec<Task>, work: &Work) {
        let workers = self.threads.min(tasks.len()).max(1);
        let remaining = std::sync::Mutex::new(tasks.into_iter());
        let remaining = &remaining;
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(move || loop {
                    let next = remaining.lock().unwrap().next();
                    match next {
                        Some(task) => work(task),
                        None => return,
                    }
                });
            }
        });
    }

    fn loss(&self, rows: &Rows, logits: &[f32], token_weight: f32) -> (Tally, Vec<f32>) {
        let label_count = self.weights.layout.label_count;
        let mut gradients = vec![0.0f32; logits.len()];
        let mut tally = Tally::default();
        for ((row, gradient_row), &label) in logits.chunks(label_count).zip(gradients.chunks_mut(label_count)).zip(&rows.labels) {
            if label == IGNORED_LABEL {
                continue;
            }
            let label = label as usize;
            gradient_row.copy_from_slice(row);
            ner::softmax(gradient_row);
            let predicted = (0..label_count).max_by(|&left, &right| row[left].total_cmp(&row[right])).unwrap_or(0);
            tally.loss -= (gradient_row[label].max(f32::MIN_POSITIVE) as f64).ln();
            tally.labeled_tokens += 1;
            tally.correct_tokens += (predicted == label) as usize;
            gradient_row[label] -= 1.0;
            for value in gradient_row.iter_mut() {
                *value *= token_weight;
            }
        }
        (tally, gradients)
    }

    fn backward(&self, rows: &Rows, forward: &Forward, logit_gradients: &[f32], gradients: &mut [f32]) {
        let layout = &self.weights.layout;
        let (hidden, total) = (layout.hidden_size, rows.positions.len());
        let mut hidden_gradient = self.dense_backward(forward.final_hidden(), logit_gradients, total, &layout.classifier, gradients);
        for (index, layer) in layout.layers.iter().enumerate().rev().take_while(|(index, _)| *index >= layout.first_trained_layer) {
            let cache = &forward.layers[index];
            let input = forward.layer_input(index);
            let output_sum_gradient = self.layer_norm_backward(&cache.output, &hidden_gradient, &layer.output_norm, gradients);
            let mut activated_gradient = self.dense_backward(&cache.activated, &output_sum_gradient, total, &layer.output, gradients);
            let mut cumulative = cache.intermediate.clone();
            for_each_row_block(&mut cumulative, layer.intermediate.outputs, self.threads, |_, block| ner::normal_cdf(block));
            let intermediate = &cache.intermediate;
            let cumulative = &cumulative;
            for_each_row_block(&mut activated_gradient, layer.intermediate.outputs, self.threads, |first_row, block| {
                let start = first_row * layer.intermediate.outputs;
                for (offset, gradient) in block.iter_mut().enumerate() {
                    let input = intermediate[start + offset];
                    let density = (-0.5 * input * input).exp() * std::f32::consts::FRAC_2_SQRT_PI * std::f32::consts::FRAC_1_SQRT_2 * 0.5;
                    *gradient *= cumulative[start + offset] + input * density;
                }
            });
            let mut attended_gradient = self.dense_backward(&cache.attention.output, &activated_gradient, total, &layer.intermediate, gradients);
            add_in_place(&mut attended_gradient, &output_sum_gradient);
            let attention_sum_gradient = self.layer_norm_backward(&cache.attention, &attended_gradient, &layer.attention_norm, gradients);
            let context_gradient = self.dense_backward(&cache.context, &attention_sum_gradient, total, &layer.attention_output, gradients);
            let (query_gradient, key_gradient, value_gradient) = self.attention_backward(cache, &context_gradient, rows);
            let mut input_gradient = attention_sum_gradient;
            for (projection_gradient, dense) in [(&query_gradient, &layer.query), (&key_gradient, &layer.key), (&value_gradient, &layer.value)] {
                let from_projection = self.dense_backward(input, projection_gradient, total, dense, gradients);
                add_in_place(&mut input_gradient, &from_projection);
            }
            hidden_gradient = input_gradient;
        }
        if layout.first_trained_layer > 0 {
            return;
        }
        let embedded_gradient = self.layer_norm_backward(&forward.embedding, &hidden_gradient, &layout.embedding_norm, gradients);
        let token_type_range = layout.token_type_embeddings.start..layout.token_type_embeddings.start + hidden;
        for (&(_, position), row) in rows.positions.iter().zip(embedded_gradient.chunks(hidden)) {
            let position_start = layout.position_embeddings.start + position * hidden;
            add_in_place(&mut gradients[position_start..position_start + hidden], row);
            add_in_place(&mut gradients[token_type_range.clone()], row);
        }
    }
}

fn split_off_front<'rest>(rest: &mut &'rest mut [f32], length: usize) -> &'rest mut [f32] {
    let (front, back) = std::mem::take(rest).split_at_mut(length);
    *rest = back;
    front
}

fn head_vector(matrix: &[f32], row: usize, hidden: usize, head: usize, head_size: usize) -> &[f32] {
    let start = row * hidden + head * head_size;
    &matrix[start..start + head_size]
}

fn dot(left: &[f32], right: &[f32]) -> f32 {
    let whole_lanes = left.len() / LANES * LANES;
    let mut sums = f32x8::splat(0.0);
    for lane in (0..whole_lanes).step_by(LANES) {
        sums = f32x8::from_slice(&left[lane..lane + LANES]).mul_add(f32x8::from_slice(&right[lane..lane + LANES]), sums);
    }
    sums.reduce_sum() + left[whole_lanes..].iter().zip(&right[whole_lanes..]).map(|(left, right)| left * right).sum::<f32>()
}

fn add_scaled(target: &mut [f32], addend: &[f32], scale: f32) {
    let whole_lanes = target.len() / LANES * LANES;
    let factor = f32x8::splat(scale);
    for lane in (0..whole_lanes).step_by(LANES) {
        let sum = factor.mul_add(f32x8::from_slice(&addend[lane..lane + LANES]), f32x8::from_slice(&target[lane..lane + LANES]));
        sum.copy_to_slice(&mut target[lane..lane + LANES]);
    }
    for (value, addition) in target[whole_lanes..].iter_mut().zip(&addend[whole_lanes..]) {
        *value += addition * scale;
    }
}

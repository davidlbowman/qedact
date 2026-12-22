use crate::tile::LANES;
use std::ops::Range;
use std::simd::{f32x8, num::SimdFloat, StdFloat};

const VECTORS_PER_BLOCK: usize = 8;
const BLOCK: usize = VECTORS_PER_BLOCK * LANES;
const QUERIES_PER_TILE: usize = 4;

struct Head {
    length: usize,
    head_size: usize,
    keys_by_lane: Vec<f32>,
    values: Vec<f32>,
}

impl Head {
    fn gather(rows: &[&[f32]], column: usize, head_size: usize) -> Head {
        let length = rows.len();
        let mut keys_by_lane = vec![0.0f32; length.div_ceil(LANES) * LANES * head_size];
        let mut values = Vec::with_capacity(length * head_size);
        for (index, row) in rows.iter().enumerate() {
            let (group, lane) = (index / LANES, index % LANES);
            let group = &mut keys_by_lane[group * LANES * head_size..(group + 1) * LANES * head_size];
            for (dimension, &key) in row[column + head_size..column + 2 * head_size].iter().enumerate() {
                group[dimension * LANES + lane] = key;
            }
            values.extend_from_slice(&row[column + 2 * head_size..column + 3 * head_size]);
        }
        Head { length, head_size, keys_by_lane, values }
    }

    fn score(&self, query: &[f32], scale: f32, scores: &mut [f32]) {
        let scale = f32x8::splat(scale);
        for (group, scores) in self.keys_by_lane.chunks_exact(LANES * self.head_size).zip(scores.chunks_exact_mut(LANES)) {
            (dots(query, group) * scale).copy_to_slice(scores);
        }
    }

    fn weigh_values(&self, weights: &[f32], attended: &mut [f32]) {
        let mut column = 0;
        while column + BLOCK <= self.head_size {
            self.weigh_block(weights, column, &mut attended[column..column + BLOCK]);
            column += BLOCK;
        }
        while column < self.head_size {
            let mut sum = f32x8::splat(0.0);
            for (row, &weight) in self.values.chunks_exact(self.head_size).zip(weights) {
                sum = f32x8::splat(weight).mul_add(f32x8::from_slice(&row[column..column + LANES]), sum);
            }
            sum.copy_to_slice(&mut attended[column..column + LANES]);
            column += LANES;
        }
    }

    fn weigh_block(&self, weights: &[f32], column: usize, attended: &mut [f32]) {
        let mut sums = [f32x8::splat(0.0); VECTORS_PER_BLOCK];
        for (row, &weight) in self.values.chunks_exact(self.head_size).zip(weights) {
            let weight = f32x8::splat(weight);
            let row = &row[column..column + BLOCK];
            for vector in 0..VECTORS_PER_BLOCK {
                sums[vector] = weight.mul_add(f32x8::from_slice(&row[vector * LANES..(vector + 1) * LANES]), sums[vector]);
            }
        }
        for (sum, lanes) in sums.into_iter().zip(attended.chunks_exact_mut(LANES)) {
            sum.copy_to_slice(lanes);
        }
    }
}

fn dots(query: &[f32], keys_by_lane: &[f32]) -> f32x8 {
    let mut sums = [f32x8::splat(0.0); LANES];
    for (query, keys) in query.chunks_exact(LANES).zip(keys_by_lane.chunks_exact(LANES * LANES)) {
        for dimension in 0..LANES {
            sums[dimension] = f32x8::splat(query[dimension]).mul_add(f32x8::from_slice(&keys[dimension * LANES..(dimension + 1) * LANES]), sums[dimension]);
        }
    }
    sums[1..].iter().fold(sums[0], |total, &sum| total + sum)
}

pub fn head_attention(rows: &[&[f32]], column: usize, head_size: usize, query_rows: Range<usize>) -> Vec<f32> {
    let head = Head::gather(rows, column, head_size);
    let length = head.length;
    let scale = 1.0 / (head_size as f32).sqrt();
    let padded = length.div_ceil(LANES) * LANES;
    let mut scores = vec![0.0f32; QUERIES_PER_TILE * padded];
    let mut attended = vec![0.0f32; query_rows.len() * head_size];
    for (queries, attended) in rows[query_rows].chunks(QUERIES_PER_TILE).zip(attended.chunks_mut(QUERIES_PER_TILE * head_size)) {
        for (query, scores) in queries.iter().zip(scores.chunks_exact_mut(padded)) {
            head.score(&query[column..column + head_size], scale, scores);
            exponentiate(&mut scores[..length]);
        }
        let sums = sums_in_order(&scores, padded, length);
        for ((scores, attended), sum) in scores.chunks_exact_mut(padded).zip(attended.chunks_exact_mut(head_size)).zip(sums) {
            divide(&mut scores[..length], sum);
            head.weigh_values(&scores[..length], attended);
        }
    }
    attended
}

fn exponentiate(values: &mut [f32]) {
    let max = values.iter().fold(f32::NEG_INFINITY, |max, &value| max.max(value));
    let max_lanes = f32x8::splat(max);
    let whole = values.len() / LANES * LANES;
    for lanes in values[..whole].chunks_exact_mut(LANES) {
        (f32x8::from_slice(lanes) - max_lanes).exp().copy_to_slice(lanes);
    }
    for value in values[whole..].iter_mut() {
        *value = (*value - max).exp();
    }
}

fn sums_in_order(rows: &[f32], stride: usize, length: usize) -> [f32; QUERIES_PER_TILE] {
    let rows: [&[f32]; QUERIES_PER_TILE] = std::array::from_fn(|row| &rows[row * stride..row * stride + length]);
    let mut sums = [0.0f32; QUERIES_PER_TILE];
    for column in 0..length {
        for row in 0..QUERIES_PER_TILE {
            sums[row] += rows[row][column];
        }
    }
    sums
}

fn divide(values: &mut [f32], divisor: f32) {
    let lanes_divisor = f32x8::splat(divisor);
    let whole = values.len() / LANES * LANES;
    for lanes in values[..whole].chunks_exact_mut(LANES) {
        (f32x8::from_slice(lanes) / lanes_divisor).copy_to_slice(lanes);
    }
    for value in values[whole..].iter_mut() {
        *value /= divisor;
    }
}

pub fn softmax(values: &mut [f32]) {
    exponentiate(values);
    let mut sum = 0.0f32;
    for &value in values.iter() {
        sum += value;
    }
    divide(values, sum);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_attention(rows: &[&[f32]], column: usize, head_size: usize) -> Vec<f32> {
        let length = rows.len();
        let vector = |row: usize, which: usize| &rows[row][column + which * head_size..column + (which + 1) * head_size];
        let scale = 1.0 / (head_size as f32).sqrt();
        let mut attended = vec![0.0f32; length * head_size];
        for query_row in 0..length {
            let mut scores: Vec<f32> = (0..length).map(|key_row| dot_by_lanes(vector(query_row, 0), vector(key_row, 1)) * scale).collect();
            let max = scores.iter().fold(f32::NEG_INFINITY, |max, &score| max.max(score));
            let mut sum = 0.0f32;
            for score in scores.iter_mut() {
                *score = (*score - max).exp();
                sum += *score;
            }
            for (value_row, score) in scores.iter().enumerate() {
                for (total, value) in attended[query_row * head_size..(query_row + 1) * head_size].iter_mut().zip(vector(value_row, 2)) {
                    *total = (*score / sum).mul_add(*value, *total);
                }
            }
        }
        attended
    }

    fn dot_by_lanes(query: &[f32], key: &[f32]) -> f32 {
        let mut sums = [0.0f32; LANES];
        for (dimension, (left, right)) in query.iter().zip(key).enumerate() {
            sums[dimension % LANES] = left.mul_add(*right, sums[dimension % LANES]);
        }
        sums[1..].iter().fold(sums[0], |total, sum| total + sum)
    }

    #[test]
    fn gives_the_bits_that_one_pair_at_a_time_gives() {
        for (head_size, heads) in [(16, 3), (64, 2), (80, 1)] {
            let row_width = 3 * head_size * heads;
            let numbers: Vec<f32> = (0..row_width * 40).map(|index| ((index * 7919 % 2003) as f32 - 1001.0) * 0.0013).collect();
            let rows: Vec<&[f32]> = numbers.chunks(row_width).collect();
            let column = 3 * head_size * (heads - 1);
            for (start, length) in [(3, 1), (2, 7), (1, 8), (5, 35)] {
                let rows = &rows[start..start + length];
                let bits = |values: &[f32]| values.iter().map(|value| value.to_bits()).collect::<Vec<u32>>();
                let expected = bits(&plain_attention(rows, column, head_size));
                let split = length / 3;
                let mut found = bits(&head_attention(rows, column, head_size, 0..split));
                found.extend(bits(&head_attention(rows, column, head_size, split..length)));
                assert!(found == expected, "head size {head_size}, {length} rows from {start}");
            }
        }
    }

    #[test]
    fn softmax_sums_to_one() {
        let mut values = [1.0f32, 2.0, 3.0];
        softmax(&mut values);
        assert!((values.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!((values[2] - 0.66524096).abs() < 1e-6);
    }
}

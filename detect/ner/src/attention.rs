use std::ops::Range;
use std::simd::{f32x8, num::SimdFloat, StdFloat};

pub const LANES: usize = 8;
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
        for (i, row) in rows.iter().enumerate() {
            let group = &mut keys_by_lane[i / LANES * LANES * head_size..(i / LANES + 1) * LANES * head_size];
            for (dimension, &key) in row[column + head_size..column + 2 * head_size].iter().enumerate() {
                group[dimension * LANES + i % LANES] = key;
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
        let zero = f32x8::splat(0.0);
        let (mut s0, mut s1, mut s2, mut s3, mut s4, mut s5, mut s6, mut s7) = (zero, zero, zero, zero, zero, zero, zero, zero);
        for (row, &weight) in self.values.chunks_exact(self.head_size).zip(weights) {
            let weight = f32x8::splat(weight);
            let row = &row[column..column + BLOCK];
            s0 = weight.mul_add(f32x8::from_slice(&row[0..8]), s0);
            s1 = weight.mul_add(f32x8::from_slice(&row[8..16]), s1);
            s2 = weight.mul_add(f32x8::from_slice(&row[16..24]), s2);
            s3 = weight.mul_add(f32x8::from_slice(&row[24..32]), s3);
            s4 = weight.mul_add(f32x8::from_slice(&row[32..40]), s4);
            s5 = weight.mul_add(f32x8::from_slice(&row[40..48]), s5);
            s6 = weight.mul_add(f32x8::from_slice(&row[48..56]), s6);
            s7 = weight.mul_add(f32x8::from_slice(&row[56..64]), s7);
        }
        for (sum, lanes) in [s0, s1, s2, s3, s4, s5, s6, s7].into_iter().zip(attended.chunks_exact_mut(LANES)) {
            sum.copy_to_slice(lanes);
        }
    }
}

fn dots(query: &[f32], keys_by_lane: &[f32]) -> f32x8 {
    let zero = f32x8::splat(0.0);
    let (mut s0, mut s1, mut s2, mut s3, mut s4, mut s5, mut s6, mut s7) = (zero, zero, zero, zero, zero, zero, zero, zero);
    for (query, keys) in query.chunks_exact(LANES).zip(keys_by_lane.chunks_exact(LANES * LANES)) {
        s0 = f32x8::splat(query[0]).mul_add(f32x8::from_slice(&keys[0..8]), s0);
        s1 = f32x8::splat(query[1]).mul_add(f32x8::from_slice(&keys[8..16]), s1);
        s2 = f32x8::splat(query[2]).mul_add(f32x8::from_slice(&keys[16..24]), s2);
        s3 = f32x8::splat(query[3]).mul_add(f32x8::from_slice(&keys[24..32]), s3);
        s4 = f32x8::splat(query[4]).mul_add(f32x8::from_slice(&keys[32..40]), s4);
        s5 = f32x8::splat(query[5]).mul_add(f32x8::from_slice(&keys[40..48]), s5);
        s6 = f32x8::splat(query[6]).mul_add(f32x8::from_slice(&keys[48..56]), s6);
        s7 = f32x8::splat(query[7]).mul_add(f32x8::from_slice(&keys[56..64]), s7);
    }
    ((((((s0 + s1) + s2) + s3) + s4) + s5) + s6) + s7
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
    let (mut s0, mut s1, mut s2, mut s3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (r0, r1, r2, r3) = (&rows[..length], &rows[stride..stride + length], &rows[2 * stride..2 * stride + length], &rows[3 * stride..3 * stride + length]);
    for i in 0..length {
        s0 += r0[i];
        s1 += r1[i];
        s2 += r2[i];
        s3 += r3[i];
    }
    [s0, s1, s2, s3]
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
        for i in 0..length {
            let mut scores: Vec<f32> = (0..length).map(|j| dot_by_lanes(vector(i, 0), vector(j, 1)) * scale).collect();
            let max = scores.iter().fold(f32::NEG_INFINITY, |max, &score| max.max(score));
            let mut sum = 0.0f32;
            for score in scores.iter_mut() {
                *score = (*score - max).exp();
                sum += *score;
            }
            for (j, score) in scores.iter().enumerate() {
                for (total, value) in attended[i * head_size..(i + 1) * head_size].iter_mut().zip(vector(j, 2)) {
                    *total = (*score / sum).mul_add(*value, *total);
                }
            }
        }
        attended
    }

    fn dot_by_lanes(a: &[f32], b: &[f32]) -> f32 {
        let mut sums = [0.0f32; LANES];
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            sums[i % LANES] = a.mul_add(*b, sums[i % LANES]);
        }
        sums[1..].iter().fold(sums[0], |total, sum| total + sum)
    }

    #[test]
    fn gives_the_bits_that_one_pair_at_a_time_gives() {
        for (head_size, heads) in [(16, 3), (64, 2), (80, 1)] {
            let row_width = 3 * head_size * heads;
            let numbers: Vec<f32> = (0..row_width * 40).map(|i| ((i * 7919 % 2003) as f32 - 1001.0) * 0.0013).collect();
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

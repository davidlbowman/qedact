//! Dense layers, `y = x Wᵀ + b`, in f32 or in 16-bit integers.
//!
//! In f32, the weights are packed in panels of 16 output columns, so that a tile of 6 input rows
//! keeps its 12 vectors of sums in registers while it reads one panel.
//!
//! In integers, each output's weights are multiples of its own scale, from -1023 to 1023, and
//! each input row is rounded to multiples of its own scale, from -8191 to 8191, when the layer
//! runs. The products are summed exactly in integers, and the sum scaled back. The compiler
//! turns the integer loop of `tile16` into `vpmaddwd`, which takes twice as many products a
//! cycle as f32's FMA, and the weights take half the memory. 8-bit weights were as fast, but
//! changed the entities found in four times as many texts.
//!
//! A layer is split among the members of a team as a grid of row blocks by panel blocks.

use crate::parallel;
use std::ops::Range;
use std::simd::{f32x8, StdFloat};

/// Output columns in a panel: two vectors.
const WIDTH: usize = 16;
/// Input rows in a tile, in f32.
const TILE: usize = 6;
/// Input rows in a tile, and outputs, in integers.
const ROWS16: usize = 4;
const COLUMNS16: usize = 2;
/// The largest rounded input, and weight.
const INPUT_RANGE: f32 = 8191.0;
const WEIGHT_RANGE: f32 = 1023.0;
/// Inputs summed in i32 at once: 256 × 8191 × 1023 < 2³¹, so no sum can overflow.
const CHUNK: usize = 256;

/// The weights' precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Precision {
    F32,
    Int16,
}

pub struct Linear {
    inputs: usize,
    outputs: usize,
    /// In f32: panel `j` holds, for each input `i` in turn, the weights from `i` to outputs
    /// `16j..16j + 16`. Outputs past the last are zero.
    panels: Vec<f32>,
    /// In integers: output `o`'s weights, `inputs` of them from `o * inputs`, and its scale.
    /// Outputs past the last, up to a whole panel, are zero.
    weights16: Vec<i16>,
    scales: Vec<f32>,
    /// The bias, with zeros past the last output.
    bias: Vec<f32>,
    precision: Precision,
}

impl Linear {
    /// From PyTorch's layout, where the weight from input `i` to output `o` is `weight[o * inputs + i]`.
    pub fn new(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize) -> Linear {
        Linear::with_precision(weight, bias, outputs, inputs, Precision::F32)
    }

    pub fn with_precision(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize, precision: Precision) -> Linear {
        let count = outputs.div_ceil(WIDTH);
        let mut padded = vec![0.0; count * WIDTH];
        padded[..outputs].copy_from_slice(bias);
        let mut layer = Linear { inputs, outputs, panels: Vec::new(), weights16: Vec::new(), scales: Vec::new(), bias: padded, precision };
        match precision {
            Precision::F32 => {
                let mut panels = vec![0.0; count * inputs * WIDTH];
                for o in 0..outputs {
                    let (j, c) = (o / WIDTH, o % WIDTH);
                    let row = &weight[o * inputs..(o + 1) * inputs];
                    let panel = &mut panels[j * inputs * WIDTH..(j + 1) * inputs * WIDTH];
                    for i in 0..inputs {
                        panel[i * WIDTH + c] = row[i];
                    }
                }
                layer.panels = panels;
            }
            Precision::Int16 => {
                let mut weights16 = vec![0i16; count * WIDTH * inputs];
                let mut scales = vec![0.0f32; count * WIDTH];
                for o in 0..outputs {
                    let row = &weight[o * inputs..(o + 1) * inputs];
                    let max = row.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    if max > 0.0 {
                        let inv = WEIGHT_RANGE / max;
                        for (q, &v) in weights16[o * inputs..(o + 1) * inputs].iter_mut().zip(row) {
                            *q = (v * inv).round().clamp(-WEIGHT_RANGE, WEIGHT_RANGE) as i16;
                        }
                        scales[o] = max / WEIGHT_RANGE;
                    }
                }
                layer.weights16 = weights16;
                layer.scales = scales;
            }
        }
        layer
    }

    /// The layer on `rows` rows of `x`, each `inputs` long, on this thread.
    pub fn apply(&self, x: &[f32], rows: usize) -> Vec<f32> {
        self.part(x, rows, 0, 1, &|_| {})
    }

    /// Member `me` of `size`'s part of the layer on `rows` rows of `x`: a block of rows by a
    /// block of panels, as `grid` splits them. `then` runs on the part, such as to apply an
    /// activation. A member left out of the grid has an empty part.
    pub fn part<F: Fn(&mut [f32])>(&self, x: &[f32], rows: usize, me: usize, size: usize, then: &F) -> Vec<f32> {
        let Some((rows, panels)) = self.block_of(rows, me, size) else { return Vec::new() };
        let width = self.columns(&panels).len();
        let mut block = vec![0.0; rows.len() * width];
        match self.precision {
            Precision::F32 => self.block(x, rows, panels, &mut block, width),
            Precision::Int16 => self.block16(x, rows, panels, &mut block, width),
        }
        then(&mut block);
        block
    }

    /// How `size` members split `rows` rows: into row blocks by panel blocks, so that the
    /// member with the most work has as little as can be, with as few row blocks as that
    /// allows, since each row block reads all the weights.
    fn grid(&self, rows: usize, size: usize) -> (usize, usize) {
        let panels = self.outputs.div_ceil(WIDTH).max(1);
        let tiles = rows.div_ceil(TILE).max(1);
        let mut best = (1, size.min(panels).max(1));
        let mut cost = usize::MAX;
        for across in 1..=size.min(tiles).max(1) {
            let down = (size / across).min(panels).max(1);
            let c = tiles.div_ceil(across) * panels.div_ceil(down);
            if c < cost {
                cost = c;
                best = (across, down);
            }
        }
        best
    }

    /// Member `me`'s rows and panels, if it has any.
    fn block_of(&self, rows: usize, me: usize, size: usize) -> Option<(Range<usize>, Range<usize>)> {
        let (across, down) = self.grid(rows, size);
        if me >= across * down {
            return None;
        }
        let tiles = parallel::share(rows.div_ceil(TILE), me / down, across);
        let block = (tiles.start * TILE).min(rows)..(tiles.end * TILE).min(rows);
        Some((block, parallel::share(self.outputs.div_ceil(WIDTH), me % down, down)))
    }

    /// The parts of every member, in order, as the whole result: `rows` rows of `outputs`.
    pub fn join(&self, parts: &[&[f32]], rows: usize) -> Vec<f32> {
        if parts.len() == 1 {
            return parts[0].to_vec();
        }
        let size = parts.len();
        let mut out = vec![0.0; rows * self.outputs];
        for (me, part) in parts.iter().enumerate() {
            let Some((block, panels)) = self.block_of(rows, me, size) else { continue };
            let columns = self.columns(&panels);
            let width = columns.len();
            for (i, r) in block.enumerate() {
                out[r * self.outputs + columns.start..r * self.outputs + columns.end].copy_from_slice(&part[i * width..(i + 1) * width]);
            }
        }
        out
    }

    /// The output columns of some panels.
    fn columns(&self, panels: &Range<usize>) -> Range<usize> {
        self.outputs.min(panels.start * WIDTH)..self.outputs.min(panels.end * WIDTH)
    }

    /// Rows `rows` of `x` through `panels`, into `out`, whose rows are `stride` long and start at
    /// the first panel's first column.
    fn block(&self, x: &[f32], rows: Range<usize>, panels: Range<usize>, out: &mut [f32], stride: usize) {
        let k = self.inputs;
        let zeros = vec![0.0f32; k];
        let count = rows.end - rows.start;
        for j in panels.clone() {
            let panel = &self.panels[j * k * WIDTH..(j + 1) * k * WIDTH];
            let bias = &self.bias[j * WIDTH..(j + 1) * WIDTH];
            let column = (j - panels.start) * WIDTH;
            let columns = WIDTH.min(self.outputs - j * WIDTH);
            let mut r = 0;
            while r < count {
                let n = TILE.min(count - r);
                let row = |t: usize| if t < n { &x[(rows.start + r + t) * k..(rows.start + r + t + 1) * k] } else { &zeros[..] };
                let a = [row(0), row(1), row(2), row(3), row(4), row(5)];
                tile(a, panel, bias, &mut out[r * stride + column..], stride, n, columns);
                r += TILE;
            }
        }
    }

    /// The same in integers: the rows are rounded, then each tile of 4 rows by 2 outputs is
    /// summed in chunks.
    fn block16(&self, x: &[f32], rows: Range<usize>, panels: Range<usize>, out: &mut [f32], stride: usize) {
        let k = self.inputs;
        let count = rows.end - rows.start;
        let padded = count.div_ceil(ROWS16) * ROWS16;
        let mut q = vec![0i16; padded * k];
        let mut row_scales = vec![0.0f32; padded];
        for i in 0..count {
            let r = rows.start + i;
            row_scales[i] = round_row(&x[r * k..(r + 1) * k], &mut q[i * k..(i + 1) * k]);
        }
        let first = panels.start * WIDTH;
        let end = self.outputs.min(panels.end * WIDTH);
        for j in panels {
            let from = j * WIDTH;
            let to = self.outputs.min(from + WIDTH);
            let mut t = 0;
            while t < count {
                let xs = [&q[t * k..(t + 1) * k], &q[(t + 1) * k..(t + 2) * k], &q[(t + 2) * k..(t + 3) * k], &q[(t + 3) * k..(t + 4) * k]];
                let mut o = from;
                while o < to {
                    let w0 = &self.weights16[o * k..(o + 1) * k];
                    let w1 = &self.weights16[(o + 1) * k..(o + 2) * k];
                    let mut sums = [0i64; ROWS16 * COLUMNS16];
                    let mut c = 0;
                    while c < k {
                        let e = k.min(c + CHUNK);
                        let s = tile16(&xs[0][c..e], &xs[1][c..e], &xs[2][c..e], &xs[3][c..e], &w0[c..e], &w1[c..e]);
                        for (total, part) in sums.iter_mut().zip(s) {
                            *total += part as i64;
                        }
                        c = e;
                    }
                    for row in 0..ROWS16.min(count - t) {
                        for col in 0..COLUMNS16 {
                            let output = o + col;
                            if output < end {
                                let value = sums[row * COLUMNS16 + col] as f32 * (row_scales[t + row] * self.scales[output]) + self.bias[output];
                                out[(t + row) * stride + output - first] = value;
                            }
                        }
                    }
                    o += COLUMNS16;
                }
                t += ROWS16;
            }
        }
    }
}

/// Rounds a row to multiples of a scale, from -8191 to 8191, into `q`; gives the scale.
fn round_row(row: &[f32], q: &mut [i16]) -> f32 {
    let max = row.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if !(max > 0.0) || !max.is_finite() {
        return 0.0;
    }
    let inv = INPUT_RANGE / max;
    let n = row.len().min(q.len());
    for i in 0..n {
        q[i] = (row[i] * inv).round() as i16;
    }
    max / INPUT_RANGE
}

/// The sums of products of four rows of rounded inputs by two outputs' weights, in the order
/// row 0 by output 0, row 0 by output 1, row 1 by output 0, and so on. Each is below 2³¹ for
/// `CHUNK` inputs, so the wrapping sums are exact.
fn tile16(x0: &[i16], x1: &[i16], x2: &[i16], x3: &[i16], w0: &[i16], w1: &[i16]) -> [i32; 8] {
    let n = x0.len();
    let (x1, x2, x3, w0, w1) = (&x1[..n], &x2[..n], &x3[..n], &w0[..n], &w1[..n]);
    let (mut s0, mut s1, mut s2, mut s3, mut s4, mut s5, mut s6, mut s7) = (0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32);
    for k in 0..n {
        let (c0, c1) = (w0[k] as i32, w1[k] as i32);
        let (a, b, c, d) = (x0[k] as i32, x1[k] as i32, x2[k] as i32, x3[k] as i32);
        s0 = s0.wrapping_add(a.wrapping_mul(c0));
        s1 = s1.wrapping_add(a.wrapping_mul(c1));
        s2 = s2.wrapping_add(b.wrapping_mul(c0));
        s3 = s3.wrapping_add(b.wrapping_mul(c1));
        s4 = s4.wrapping_add(c.wrapping_mul(c0));
        s5 = s5.wrapping_add(c.wrapping_mul(c1));
        s6 = s6.wrapping_add(d.wrapping_mul(c0));
        s7 = s7.wrapping_add(d.wrapping_mul(c1));
    }
    [s0, s1, s2, s3, s4, s5, s6, s7]
}

/// Six rows of inputs times one panel, plus the bias. The first `rows` rows of sums, and their
/// first `columns` columns, go to `out`, whose rows are `stride` apart.
fn tile(a: [&[f32]; TILE], panel: &[f32], bias: &[f32], out: &mut [f32], stride: usize, rows: usize, columns: usize) {
    let [a0, a1, a2, a3, a4, a5] = a;
    let b0 = f32x8::from_slice(&bias[0..8]);
    let b1 = f32x8::from_slice(&bias[8..16]);
    let (mut c00, mut c01, mut c10, mut c11, mut c20, mut c21) = (b0, b1, b0, b1, b0, b1);
    let (mut c30, mut c31, mut c40, mut c41, mut c50, mut c51) = (b0, b1, b0, b1, b0, b1);
    for p in 0..a0.len() {
        let w = &panel[p * WIDTH..p * WIDTH + WIDTH];
        let w0 = f32x8::from_slice(&w[0..8]);
        let w1 = f32x8::from_slice(&w[8..16]);
        let x = f32x8::splat(a0[p]);
        c00 = x.mul_add(w0, c00);
        c01 = x.mul_add(w1, c01);
        let x = f32x8::splat(a1[p]);
        c10 = x.mul_add(w0, c10);
        c11 = x.mul_add(w1, c11);
        let x = f32x8::splat(a2[p]);
        c20 = x.mul_add(w0, c20);
        c21 = x.mul_add(w1, c21);
        let x = f32x8::splat(a3[p]);
        c30 = x.mul_add(w0, c30);
        c31 = x.mul_add(w1, c31);
        let x = f32x8::splat(a4[p]);
        c40 = x.mul_add(w0, c40);
        c41 = x.mul_add(w1, c41);
        let x = f32x8::splat(a5[p]);
        c50 = x.mul_add(w0, c50);
        c51 = x.mul_add(w1, c51);
    }
    let sums = [(c00, c01), (c10, c11), (c20, c21), (c30, c31), (c40, c41), (c50, c51)];
    for r in 0..rows {
        let mut all = [0.0f32; WIDTH];
        sums[r].0.copy_to_slice(&mut all[0..8]);
        sums[r].1.copy_to_slice(&mut all[8..16]);
        out[r * stride..r * stride + columns].copy_from_slice(&all[..columns]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plain sum, for checking.
    fn reference(x: &[f32], weight: &[f32], bias: &[f32], rows: usize, outputs: usize, inputs: usize) -> Vec<f32> {
        let mut out = vec![0.0; rows * outputs];
        for r in 0..rows {
            for o in 0..outputs {
                let mut sum = bias[o] as f64;
                for i in 0..inputs {
                    sum += x[r * inputs + i] as f64 * weight[o * inputs + i] as f64;
                }
                out[r * outputs + o] = sum as f32;
            }
        }
        out
    }

    fn check(rows: usize, outputs: usize, inputs: usize, members: usize, precision: Precision) {
        let x: Vec<f32> = (0..rows * inputs).map(|i| ((i * 7 % 13) as f32 - 6.0) * 0.1).collect();
        let weight: Vec<f32> = (0..outputs * inputs).map(|i| ((i * 5 % 11) as f32 - 5.0) * 0.05).collect();
        let bias: Vec<f32> = (0..outputs).map(|o| o as f32 * 0.01).collect();
        let layer = Linear::with_precision(&weight, &bias, outputs, inputs, precision);
        let parts: Vec<Vec<f32>> = (0..members).map(|me| layer.part(&x, rows, me, members, &|_| {})).collect();
        let views: Vec<&[f32]> = parts.iter().map(|p| p.as_slice()).collect();
        let found = layer.join(&views, rows);
        let expected = reference(&x, &weight, &bias, rows, outputs, inputs);
        assert_eq!(found.len(), expected.len());
        // These weights are at most 0.25, so rounding moves each by at most 0.00013.
        let tolerance = if precision == Precision::F32 { 1e-4 } else { 2e-4 * inputs as f32 + 1e-3 };
        for (a, b) in found.iter().zip(&expected) {
            assert!((a - b).abs() < tolerance, "{a} vs {b} ({rows} {outputs} {inputs} {members} {precision:?})");
        }
    }

    #[test]
    fn matches_the_plain_sum() {
        for precision in [Precision::F32, Precision::Int16] {
            check(1, 9, 5, 1, precision);
            check(7, 16, 3, 2, precision);
            check(13, 40, 17, 3, precision);
            check(200, 33, 8, 2, precision);
            check(5, 32, 4, 4, precision);
            check(0, 16, 4, 2, precision);
            check(75, 768, 64, 32, precision);
            check(75, 96, 1100, 7, precision);
            check(800, 48, 16, 5, precision);
        }
    }

    #[test]
    fn integers_sum_exactly() {
        // Weights of ±1 and inputs at the extremes: the largest sums a chunk can have, and
        // more inputs than a chunk.
        let inputs = 3 * CHUNK + 5;
        let weight = vec![1.0f32; inputs];
        let x = vec![-2.0f32; inputs];
        let layer = Linear::with_precision(&weight, &[0.0], 1, inputs, Precision::Int16);
        let y = layer.apply(&x, 1);
        assert!((y[0] + 2.0 * inputs as f32).abs() < 1e-2, "{}", y[0]);
    }

    #[test]
    fn then_sees_the_part() {
        let layer = Linear::new(&[1.0, 2.0], &[0.5], 1, 2);
        let part = layer.part(&[1.0, 1.0, 2.0, 0.0], 2, 0, 1, &|block| block.iter_mut().for_each(|v| *v *= 2.0));
        assert_eq!(part, vec![7.0, 5.0]);
        assert_eq!(layer.apply(&[1.0, 1.0], 1), vec![3.5]);
    }
}

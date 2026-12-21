//! Dense layers, `y = x Wᵀ + b`. The weights are packed in panels of 16 output columns, so that
//! a tile of 6 input rows keeps its 12 vectors of sums in registers while it reads one panel.

use crate::parallel;
use std::ops::Range;
use std::simd::{f32x8, StdFloat};

/// Output columns in a panel: two vectors.
const WIDTH: usize = 16;
/// Input rows in a tile.
const TILE: usize = 6;

pub struct Linear {
    inputs: usize,
    outputs: usize,
    /// Panel `j` holds, for each input `i` in turn, the weights from `i` to outputs `16j..16j + 16`.
    /// Outputs past the last are zero.
    panels: Vec<f32>,
    /// The bias, with zeros past the last output.
    bias: Vec<f32>,
}

impl Linear {
    /// From PyTorch's layout, where the weight from input `i` to output `o` is `weight[o * inputs + i]`.
    pub fn new(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize) -> Linear {
        let count = outputs.div_ceil(WIDTH);
        let mut panels = vec![0.0; count * inputs * WIDTH];
        for o in 0..outputs {
            let (j, c) = (o / WIDTH, o % WIDTH);
            let row = &weight[o * inputs..(o + 1) * inputs];
            let panel = &mut panels[j * inputs * WIDTH..(j + 1) * inputs * WIDTH];
            for i in 0..inputs {
                panel[i * WIDTH + c] = row[i];
            }
        }
        let mut padded = vec![0.0; count * WIDTH];
        padded[..outputs].copy_from_slice(bias);
        Linear { inputs, outputs, panels, bias: padded }
    }

    /// The layer on `rows` rows of `x`, each `inputs` long, on this thread.
    pub fn apply(&self, x: &[f32], rows: usize) -> Vec<f32> {
        self.join(&[&self.part(x, rows, 0, 1, &|_| {})], rows)
    }

    /// Member `me` of `size`'s part of the layer on `rows` rows of `x`: all the rows, for its
    /// share of the panels. `then` runs on the part, such as to apply an activation.
    pub fn part<F: Fn(&mut [f32])>(&self, x: &[f32], rows: usize, me: usize, size: usize, then: &F) -> Vec<f32> {
        let panels = parallel::share(self.outputs.div_ceil(WIDTH), me, size);
        let mut block = self.panels(x, rows, panels);
        then(&mut block);
        block
    }

    /// The output columns `columns`, whose ends are multiples of 16 or the last output, for
    /// `rows` rows of `x`: `rows` rows of their width.
    pub fn columns_of(&self, x: &[f32], rows: usize, columns: Range<usize>) -> Vec<f32> {
        self.panels(x, rows, columns.start / WIDTH..columns.end.div_ceil(WIDTH))
    }

    fn panels(&self, x: &[f32], rows: usize, panels: Range<usize>) -> Vec<f32> {
        let width = self.columns(&panels).len();
        let mut block = vec![0.0; rows * width];
        self.block(x, 0..rows, panels, &mut block, width);
        block
    }

    /// The parts of every member, in order, as the whole result: `rows` rows of `outputs`.
    pub fn join(&self, parts: &[&[f32]], rows: usize) -> Vec<f32> {
        if parts.len() == 1 {
            return parts[0].to_vec();
        }
        let size = parts.len();
        let mut out = vec![0.0; rows * self.outputs];
        for (me, part) in parts.iter().enumerate() {
            let columns = self.columns(&parallel::share(self.outputs.div_ceil(WIDTH), me, size));
            let width = columns.len();
            for r in 0..rows {
                out[r * self.outputs + columns.start..r * self.outputs + columns.end]
                    .copy_from_slice(&part[r * width..(r + 1) * width]);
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

    fn check(rows: usize, outputs: usize, inputs: usize, members: usize) {
        let x: Vec<f32> = (0..rows * inputs).map(|i| ((i * 7 % 13) as f32 - 6.0) * 0.1).collect();
        let weight: Vec<f32> = (0..outputs * inputs).map(|i| ((i * 5 % 11) as f32 - 5.0) * 0.05).collect();
        let bias: Vec<f32> = (0..outputs).map(|o| o as f32 * 0.01).collect();
        let layer = Linear::new(&weight, &bias, outputs, inputs);
        let parts: Vec<Vec<f32>> = (0..members).map(|me| layer.part(&x, rows, me, members, &|_| {})).collect();
        let views: Vec<&[f32]> = parts.iter().map(|p| p.as_slice()).collect();
        let found = layer.join(&views, rows);
        let expected = reference(&x, &weight, &bias, rows, outputs, inputs);
        for (a, b) in found.iter().zip(&expected) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
    }

    #[test]
    fn matches_the_plain_sum() {
        check(1, 9, 5, 1);
        check(7, 16, 3, 2);
        check(13, 40, 17, 3);
        check(200, 33, 8, 2);
        check(5, 32, 4, 4);
        check(0, 16, 4, 2);
    }

    #[test]
    fn then_sees_the_part() {
        let layer = Linear::new(&[1.0, 2.0], &[0.5], 1, 2);
        let part = layer.part(&[1.0, 1.0, 2.0, 0.0], 2, 0, 1, &|block| block.iter_mut().for_each(|v| *v *= 2.0));
        assert_eq!(part, vec![7.0, 5.0]);
        assert_eq!(layer.apply(&[1.0, 1.0], 1), vec![3.5]);
    }
}

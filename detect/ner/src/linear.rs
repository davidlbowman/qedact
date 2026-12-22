use std::simd::{f32x8, num::SimdFloat, StdFloat};

const PANEL_WIDTH: usize = 16;
const TILE_ROWS: usize = 6;
const LANES: usize = 8;
const INT16_TILE_ROWS: usize = 4;
const INT16_TILE_COLUMNS: usize = 2;
const LARGEST_ROUNDED_INPUT: f32 = 2047.0;
const LARGEST_ROUNDED_WEIGHT: f32 = 1023.0;
const INPUTS_PER_EXACT_I32_SUM: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Precision {
    F32,
    Int16,
}

pub struct Linear {
    inputs: usize,
    outputs: usize,
    f32_panels: Vec<f32>,
    int16_weights: Vec<i16>,
    int16_weight_scales: Vec<f32>,
    padded_bias: Vec<f32>,
    precision: Precision,
}

fn largest_magnitude(values: &[f32]) -> f32 {
    let lanes = values.chunks_exact(LANES);
    let rest = lanes.remainder().iter().fold(0.0f32, |largest, value| largest.max(value.abs()));
    lanes.fold(f32x8::splat(rest), |largest, lanes| largest.simd_max(f32x8::from_slice(lanes).abs())).to_array().into_iter().fold(0.0, f32::max)
}

impl Linear {
    pub fn new(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize) -> Linear {
        Linear::with_precision(weight, bias, outputs, inputs, Precision::F32)
    }

    pub fn with_precision(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize, precision: Precision) -> Linear {
        let panel_count = outputs.div_ceil(PANEL_WIDTH);
        let mut padded_bias = vec![0.0; panel_count * PANEL_WIDTH];
        padded_bias[..outputs].copy_from_slice(bias);
        let mut layer = Linear { inputs, outputs, f32_panels: Vec::new(), int16_weights: Vec::new(), int16_weight_scales: Vec::new(), padded_bias, precision };
        let output_weights = |output: usize| &weight[output * inputs..(output + 1) * inputs];
        match precision {
            Precision::F32 => {
                let mut panels = vec![0.0; panel_count * inputs * PANEL_WIDTH];
                for output in 0..outputs {
                    let (panel, column) = (output / PANEL_WIDTH, output % PANEL_WIDTH);
                    let panel = &mut panels[panel * inputs * PANEL_WIDTH..(panel + 1) * inputs * PANEL_WIDTH];
                    for (input, &value) in output_weights(output).iter().enumerate() {
                        panel[input * PANEL_WIDTH + column] = value;
                    }
                }
                layer.f32_panels = panels;
            }
            Precision::Int16 => {
                let mut rounded = vec![0i16; panel_count * PANEL_WIDTH * inputs];
                let mut scales = vec![0.0f32; panel_count * PANEL_WIDTH];
                for output in 0..outputs {
                    let row = output_weights(output);
                    let largest = largest_magnitude(row);
                    if largest > 0.0 {
                        let to_rounded = LARGEST_ROUNDED_WEIGHT / largest;
                        for (rounded, &value) in rounded[output * inputs..(output + 1) * inputs].iter_mut().zip(row) {
                            *rounded = (value * to_rounded).round().clamp(-LARGEST_ROUNDED_WEIGHT, LARGEST_ROUNDED_WEIGHT) as i16;
                        }
                        scales[output] = largest / LARGEST_ROUNDED_WEIGHT;
                    }
                }
                layer.int16_weights = rounded;
                layer.int16_weight_scales = scales;
            }
        }
        layer
    }

    pub fn apply(&self, x: &[f32]) -> Vec<f32> {
        let rows = x.len() / self.inputs;
        let mut y = vec![0.0; rows * self.outputs];
        match self.precision {
            Precision::F32 => self.apply_f32(x, rows, &mut y),
            Precision::Int16 => self.apply_int16(x, rows, &mut y),
        }
        y
    }

    fn apply_f32(&self, x: &[f32], rows: usize, y: &mut [f32]) {
        let inputs = self.inputs;
        let zeros = vec![0.0f32; inputs];
        for (panel_index, panel) in self.f32_panels.chunks(inputs * PANEL_WIDTH).enumerate() {
            let first_column = panel_index * PANEL_WIDTH;
            let bias = &self.padded_bias[first_column..first_column + PANEL_WIDTH];
            let columns = PANEL_WIDTH.min(self.outputs - first_column);
            for tile_start in (0..rows).step_by(TILE_ROWS) {
                let tile_rows = TILE_ROWS.min(rows - tile_start);
                let row = |t: usize| if t < tile_rows { &x[(tile_start + t) * inputs..(tile_start + t + 1) * inputs] } else { &zeros[..] };
                let tile = [row(0), row(1), row(2), row(3), row(4), row(5)];
                f32_tile(tile, panel, bias, &mut y[tile_start * self.outputs + first_column..], self.outputs, tile_rows, columns);
            }
        }
    }

    fn apply_int16(&self, x: &[f32], row_count: usize, y: &mut [f32]) {
        let inputs = self.inputs;
        let padded_rows = row_count.div_ceil(INT16_TILE_ROWS) * INT16_TILE_ROWS;
        let mut rounded = vec![0i16; padded_rows * inputs];
        let mut row_scales = vec![0.0f32; padded_rows];
        for row in 0..row_count {
            row_scales[row] = round_row_to_int16(&x[row * inputs..(row + 1) * inputs], &mut rounded[row * inputs..(row + 1) * inputs]);
        }
        let rounded_row = |row: usize| &rounded[row * inputs..(row + 1) * inputs];
        let weights_of = |output: usize| &self.int16_weights[output * inputs..(output + 1) * inputs];
        for panel_start in (0..self.outputs).step_by(PANEL_WIDTH) {
            let panel_end = self.outputs.min(panel_start + PANEL_WIDTH);
            let mut tile_start = 0;
            while tile_start < row_count {
                let tile = [rounded_row(tile_start), rounded_row(tile_start + 1), rounded_row(tile_start + 2), rounded_row(tile_start + 3)];
                let mut output = panel_start;
                while output < panel_end {
                    let (weights0, weights1) = (weights_of(output), weights_of(output + 1));
                    let mut sums = [0i64; INT16_TILE_ROWS * INT16_TILE_COLUMNS];
                    let mut chunk_start = 0;
                    while chunk_start < inputs {
                        let chunk = chunk_start..inputs.min(chunk_start + INPUTS_PER_EXACT_I32_SUM);
                        let chunk_sums = int16_tile(
                            [&tile[0][chunk.clone()], &tile[1][chunk.clone()], &tile[2][chunk.clone()], &tile[3][chunk.clone()]],
                            &weights0[chunk.clone()],
                            &weights1[chunk.clone()],
                        );
                        for (total, chunk_sum) in sums.iter_mut().zip(chunk_sums) {
                            *total += chunk_sum as i64;
                        }
                        chunk_start = chunk.end;
                    }
                    for row in 0..INT16_TILE_ROWS.min(row_count - tile_start) {
                        for column in 0..INT16_TILE_COLUMNS {
                            let output = output + column;
                            if output < self.outputs {
                                let scale = row_scales[tile_start + row] * self.int16_weight_scales[output];
                                let value = sums[row * INT16_TILE_COLUMNS + column] as f32 * scale + self.padded_bias[output];
                                y[(tile_start + row) * self.outputs + output] = value;
                            }
                        }
                    }
                    output += INT16_TILE_COLUMNS;
                }
                tile_start += INT16_TILE_ROWS;
            }
        }
    }
}

fn round_row_to_int16(row: &[f32], rounded: &mut [i16]) -> f32 {
    let largest = largest_magnitude(row);
    if !(largest > 0.0) || !largest.is_finite() {
        return 0.0;
    }
    let to_rounded = LARGEST_ROUNDED_INPUT / largest;
    let lanes_to_rounded = f32x8::splat(to_rounded);
    let whole = row.len() / LANES * LANES;
    for (rounded, lanes) in rounded[..whole].chunks_exact_mut(LANES).zip(row[..whole].chunks_exact(LANES)) {
        (f32x8::from_slice(lanes) * lanes_to_rounded + f32x8::splat(0.5)).floor().cast::<i16>().copy_to_slice(rounded);
    }
    for (rounded, &value) in rounded[whole..].iter_mut().zip(&row[whole..]) {
        *rounded = (value * to_rounded + 0.5).floor() as i16;
    }
    largest / LARGEST_ROUNDED_INPUT
}

fn int16_tile(rows: [&[i16]; INT16_TILE_ROWS], weights0: &[i16], weights1: &[i16]) -> [i32; INT16_TILE_ROWS * INT16_TILE_COLUMNS] {
    let length = rows[0].len();
    let (x0, x1, x2, x3) = (rows[0], &rows[1][..length], &rows[2][..length], &rows[3][..length]);
    let (w0, w1) = (&weights0[..length], &weights1[..length]);
    let (mut s0, mut s1, mut s2, mut s3, mut s4, mut s5, mut s6, mut s7) = (0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32);
    for k in 0..length {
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

fn f32_tile(rows: [&[f32]; TILE_ROWS], panel: &[f32], bias: &[f32], block: &mut [f32], stride: usize, tile_rows: usize, columns: usize) {
    let [a0, a1, a2, a3, a4, a5] = rows;
    let b0 = f32x8::from_slice(&bias[0..LANES]);
    let b1 = f32x8::from_slice(&bias[LANES..PANEL_WIDTH]);
    let (mut c00, mut c01, mut c10, mut c11, mut c20, mut c21) = (b0, b1, b0, b1, b0, b1);
    let (mut c30, mut c31, mut c40, mut c41, mut c50, mut c51) = (b0, b1, b0, b1, b0, b1);
    for p in 0..a0.len() {
        let w = &panel[p * PANEL_WIDTH..p * PANEL_WIDTH + PANEL_WIDTH];
        let w0 = f32x8::from_slice(&w[0..LANES]);
        let w1 = f32x8::from_slice(&w[LANES..PANEL_WIDTH]);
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
    for row in 0..tile_rows {
        let mut panel_row = [0.0f32; PANEL_WIDTH];
        sums[row].0.copy_to_slice(&mut panel_row[0..LANES]);
        sums[row].1.copy_to_slice(&mut panel_row[LANES..PANEL_WIDTH]);
        block[row * stride..row * stride + columns].copy_from_slice(&panel_row[..columns]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_sum(x: &[f32], weight: &[f32], bias: &[f32], rows: usize, outputs: usize, inputs: usize) -> Vec<f32> {
        let mut y = vec![0.0; rows * outputs];
        for row in 0..rows {
            for output in 0..outputs {
                let mut sum = bias[output] as f64;
                for input in 0..inputs {
                    sum += x[row * inputs + input] as f64 * weight[output * inputs + input] as f64;
                }
                y[row * outputs + output] = sum as f32;
            }
        }
        y
    }

    fn assert_matches_plain_sum(rows: usize, outputs: usize, inputs: usize, precision: Precision) {
        let x: Vec<f32> = (0..rows * inputs).map(|i| ((i * 7 % 13) as f32 - 6.0) * 0.1).collect();
        let weight: Vec<f32> = (0..outputs * inputs).map(|i| ((i * 5 % 11) as f32 - 5.0) * 0.05).collect();
        let bias: Vec<f32> = (0..outputs).map(|output| output as f32 * 0.01).collect();
        let layer = Linear::with_precision(&weight, &bias, outputs, inputs, precision);
        let found = layer.apply(&x);
        let expected = plain_sum(&x, &weight, &bias, rows, outputs, inputs);
        assert_eq!(found.len(), expected.len());
        let tolerance = if precision == Precision::F32 { 1e-4 } else { 2e-4 * inputs as f32 + 1e-3 };
        for (found, wanted) in found.iter().zip(&expected) {
            assert!((found - wanted).abs() < tolerance, "{found} vs {wanted} ({rows} {outputs} {inputs} {precision:?})");
        }
    }

    #[test]
    fn matches_the_plain_sum() {
        for precision in [Precision::F32, Precision::Int16] {
            assert_matches_plain_sum(1, 9, 5, precision);
            assert_matches_plain_sum(7, 16, 3, precision);
            assert_matches_plain_sum(13, 40, 17, precision);
            assert_matches_plain_sum(200, 33, 8, precision);
            assert_matches_plain_sum(5, 32, 4, precision);
            assert_matches_plain_sum(0, 16, 4, precision);
            assert_matches_plain_sum(75, 768, 64, precision);
            assert_matches_plain_sum(75, 96, 1100, precision);
            assert_matches_plain_sum(800, 48, 16, precision);
        }
    }

    #[test]
    fn int16_sums_stay_exact_at_the_extremes_over_several_chunks() {
        let inputs = 3 * INPUTS_PER_EXACT_I32_SUM + 5;
        let weight = vec![1.0f32; inputs];
        let x = vec![-2.0f32; inputs];
        let layer = Linear::with_precision(&weight, &[0.0], 1, inputs, Precision::Int16);
        let y = layer.apply(&x);
        assert!((y[0] + 2.0 * inputs as f32).abs() < 1e-2, "{}", y[0]);
    }
}

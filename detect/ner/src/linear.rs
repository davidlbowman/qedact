use crate::tile::{multiply_tile, LANES, PANEL_WIDTH, TILE_ROWS};
use std::simd::{f32x8, num::SimdFloat, StdFloat};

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

    pub fn apply(&self, input: &[f32]) -> Vec<f32> {
        let row_count = input.len() / self.inputs;
        let mut output = vec![0.0; row_count * self.outputs];
        match self.precision {
            Precision::F32 => self.apply_f32(input, row_count, &mut output),
            Precision::Int16 => self.apply_int16(input, row_count, &mut output),
        }
        output
    }

    fn apply_f32(&self, input: &[f32], row_count: usize, output: &mut [f32]) {
        let inputs = self.inputs;
        let zeros = vec![0.0f32; inputs];
        for (panel_index, panel) in self.f32_panels.chunks(inputs * PANEL_WIDTH).enumerate() {
            let first_column = panel_index * PANEL_WIDTH;
            let bias = &self.padded_bias[first_column..first_column + PANEL_WIDTH];
            let columns = PANEL_WIDTH.min(self.outputs - first_column);
            for tile_start in (0..row_count).step_by(TILE_ROWS) {
                let row = |row: usize| if row < row_count { &input[row * inputs..(row + 1) * inputs] } else { &zeros[..] };
                let products = multiply_tile(std::array::from_fn(|offset| row(tile_start + offset)), panel, bias);
                for (row, product) in (tile_start..row_count).zip(products) {
                    let start = row * self.outputs + first_column;
                    output[start..start + columns].copy_from_slice(&product[..columns]);
                }
            }
        }
    }

    fn apply_int16(&self, input: &[f32], row_count: usize, output: &mut [f32]) {
        let inputs = self.inputs;
        let padded_rows = row_count.div_ceil(INT16_TILE_ROWS) * INT16_TILE_ROWS;
        let mut rounded = vec![0i16; padded_rows * inputs];
        let mut row_scales = vec![0.0f32; padded_rows];
        for row in 0..row_count {
            row_scales[row] = round_row_to_int16(&input[row * inputs..(row + 1) * inputs], &mut rounded[row * inputs..(row + 1) * inputs]);
        }
        let rounded_row = |row: usize| &rounded[row * inputs..(row + 1) * inputs];
        let weights_of = |column: usize| &self.int16_weights[column * inputs..(column + 1) * inputs];
        for panel_start in (0..self.outputs).step_by(PANEL_WIDTH) {
            let panel_end = self.outputs.min(panel_start + PANEL_WIDTH);
            for tile_start in (0..row_count).step_by(INT16_TILE_ROWS) {
                let tile = std::array::from_fn(|offset| rounded_row(tile_start + offset));
                for first_column in (panel_start..panel_end).step_by(INT16_TILE_COLUMNS) {
                    let sums = exact_int16_sums(tile, std::array::from_fn(|offset| weights_of(first_column + offset)));
                    for (row, row_sums) in (tile_start..row_count).zip(sums) {
                        for (column, sum) in (first_column..self.outputs).zip(row_sums) {
                            let scale = row_scales[row] * self.int16_weight_scales[column];
                            output[row * self.outputs + column] = sum as f32 * scale + self.padded_bias[column];
                        }
                    }
                }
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

fn exact_int16_sums(rows: [&[i16]; INT16_TILE_ROWS], weights: [&[i16]; INT16_TILE_COLUMNS]) -> [[i64; INT16_TILE_COLUMNS]; INT16_TILE_ROWS] {
    let inputs = rows[0].len();
    let mut totals = [[0i64; INT16_TILE_COLUMNS]; INT16_TILE_ROWS];
    for chunk_start in (0..inputs).step_by(INPUTS_PER_EXACT_I32_SUM) {
        let chunk = chunk_start..inputs.min(chunk_start + INPUTS_PER_EXACT_I32_SUM);
        let sums = int16_tile(rows.map(|row| &row[chunk.clone()]), weights.map(|weights| &weights[chunk.clone()]));
        for (total, sum) in totals.as_flattened_mut().iter_mut().zip(sums.as_flattened()) {
            *total += *sum as i64;
        }
    }
    totals
}

fn int16_tile(rows: [&[i16]; INT16_TILE_ROWS], weights: [&[i16]; INT16_TILE_COLUMNS]) -> [[i32; INT16_TILE_COLUMNS]; INT16_TILE_ROWS] {
    let inputs = rows[0].len();
    let (rows, weights) = (rows.map(|row| &row[..inputs]), weights.map(|weights| &weights[..inputs]));
    let mut sums = [[0i32; INT16_TILE_COLUMNS]; INT16_TILE_ROWS];
    for input in 0..inputs {
        for row in 0..INT16_TILE_ROWS {
            for column in 0..INT16_TILE_COLUMNS {
                let product = (rows[row][input] as i32).wrapping_mul(weights[column][input] as i32);
                sums[row][column] = sums[row][column].wrapping_add(product);
            }
        }
    }
    sums
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_sum(input: &[f32], weight: &[f32], bias: &[f32], rows: usize, outputs: usize, inputs: usize) -> Vec<f32> {
        let mut sums = vec![0.0; rows * outputs];
        for row in 0..rows {
            for output in 0..outputs {
                let mut sum = bias[output] as f64;
                for column in 0..inputs {
                    sum += input[row * inputs + column] as f64 * weight[output * inputs + column] as f64;
                }
                sums[row * outputs + output] = sum as f32;
            }
        }
        sums
    }

    fn assert_matches_plain_sum(rows: usize, outputs: usize, inputs: usize, precision: Precision) {
        let input: Vec<f32> = (0..rows * inputs).map(|index| ((index * 7 % 13) as f32 - 6.0) * 0.1).collect();
        let weight: Vec<f32> = (0..outputs * inputs).map(|index| ((index * 5 % 11) as f32 - 5.0) * 0.05).collect();
        let bias: Vec<f32> = (0..outputs).map(|output| output as f32 * 0.01).collect();
        let layer = Linear::with_precision(&weight, &bias, outputs, inputs, precision);
        let found = layer.apply(&input);
        let expected = plain_sum(&input, &weight, &bias, rows, outputs, inputs);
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
        let input = vec![-2.0f32; inputs];
        let layer = Linear::with_precision(&weight, &[0.0], 1, inputs, Precision::Int16);
        let output = layer.apply(&input);
        assert!((output[0] + 2.0 * inputs as f32).abs() < 1e-2, "{}", output[0]);
    }
}

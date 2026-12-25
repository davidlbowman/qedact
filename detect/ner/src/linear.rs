use crate::tile::{multiply_tile, LANES, PANEL_WIDTH, TILE_ROWS};
use std::simd::{f32x8, num::SimdFloat, StdFloat};

pub const INT16_TILE_ROWS: usize = 4;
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

pub struct RoundedWeights {
    pub values: Vec<i16>,
    pub scales: Vec<f32>,
}

pub fn round_weights(weight: &[f32], outputs: usize, inputs: usize) -> RoundedWeights {
    let mut values = vec![0i16; outputs * inputs];
    let mut scales = vec![0.0f32; outputs];
    for output in 0..outputs {
        let row = &weight[output * inputs..(output + 1) * inputs];
        let largest = largest_magnitude(row);
        if largest > 0.0 {
            let to_rounded = LARGEST_ROUNDED_WEIGHT / largest;
            for (rounded, &value) in values[output * inputs..(output + 1) * inputs].iter_mut().zip(row) {
                *rounded = (value * to_rounded).round().clamp(-LARGEST_ROUNDED_WEIGHT, LARGEST_ROUNDED_WEIGHT) as i16;
            }
            scales[output] = largest / LARGEST_ROUNDED_WEIGHT;
        }
    }
    RoundedWeights { values, scales }
}

fn padded_bias(bias: &[f32], outputs: usize) -> Vec<f32> {
    let mut padded = vec![0.0; outputs.div_ceil(PANEL_WIDTH) * PANEL_WIDTH];
    padded[..outputs].copy_from_slice(bias);
    padded
}

impl Linear {
    pub fn new(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize) -> Linear {
        Linear::with_precision(weight, bias, outputs, inputs, Precision::F32)
    }

    pub fn from_rounded(rounded: RoundedWeights, bias: &[f32], outputs: usize, inputs: usize) -> Linear {
        let padded_bias = padded_bias(bias, outputs);
        let RoundedWeights { mut values, mut scales } = rounded;
        values.resize(padded_bias.len() * inputs, 0);
        scales.resize(padded_bias.len(), 0.0);
        Linear { inputs, outputs, f32_panels: Vec::new(), int16_weights: values, int16_weight_scales: scales, padded_bias, precision: Precision::Int16 }
    }

    pub fn with_precision(weight: &[f32], bias: &[f32], outputs: usize, inputs: usize, precision: Precision) -> Linear {
        if precision == Precision::Int16 {
            return Linear::from_rounded(round_weights(weight, outputs, inputs), bias, outputs, inputs);
        }
        let panel_count = outputs.div_ceil(PANEL_WIDTH);
        let mut panels = vec![0.0; panel_count * inputs * PANEL_WIDTH];
        for output in 0..outputs {
            let (panel, column) = (output / PANEL_WIDTH, output % PANEL_WIDTH);
            let panel = &mut panels[panel * inputs * PANEL_WIDTH..(panel + 1) * inputs * PANEL_WIDTH];
            for (input, &value) in weight[output * inputs..(output + 1) * inputs].iter().enumerate() {
                panel[input * PANEL_WIDTH + column] = value;
            }
        }
        Linear { inputs, outputs, f32_panels: panels, int16_weights: Vec::new(), int16_weight_scales: Vec::new(), padded_bias: padded_bias(bias, outputs), precision }
    }

    pub fn apply(&self, input: &[f32]) -> Vec<f32> {
        self.apply_as_member(input, 0, 1)
    }

    pub fn apply_as_member(&self, input: &[f32], member: usize, members: usize) -> Vec<f32> {
        let row_count = input.len() / self.inputs;
        let mut output = vec![0.0; row_count * self.outputs];
        let panel_count = self.padded_bias.len() / PANEL_WIDTH;
        let own_first_panel = panel_count * member / members.max(1);
        let panels = (0..panel_count).map(|step| (own_first_panel + step) % panel_count);
        match self.precision {
            Precision::F32 => self.apply_f32(input, row_count, panels, &mut output),
            Precision::Int16 => self.apply_int16(input, row_count, panels, &mut output),
        }
        output
    }

    fn apply_f32(&self, input: &[f32], row_count: usize, panels: impl Iterator<Item = usize>, output: &mut [f32]) {
        let inputs = self.inputs;
        let zeros = vec![0.0f32; inputs];
        for panel_index in panels {
            let panel = &self.f32_panels[panel_index * inputs * PANEL_WIDTH..(panel_index + 1) * inputs * PANEL_WIDTH];
            let first_column = panel_index * PANEL_WIDTH;
            let bias = &self.padded_bias[first_column..first_column + PANEL_WIDTH];
            let columns = PANEL_WIDTH.min(self.outputs - first_column);
            for tile_start in (0..row_count).step_by(TILE_ROWS) {
                let row = |row: usize| if row < row_count { &input[row * inputs..(row + 1) * inputs] } else { &zeros[..] };
                let products = multiply_tile(std::array::from_fn(|offset| row(tile_start + offset)), panel, bias);
                for (row, product) in (tile_start..row_count).zip(&products) {
                    let start = row * self.outputs + first_column;
                    output[start..start + columns].copy_from_slice(&product[..columns]);
                }
            }
        }
    }

    fn apply_int16(&self, input: &[f32], row_count: usize, panels: impl Iterator<Item = usize>, output: &mut [f32]) {
        let inputs = self.inputs;
        let padded_rows = row_count.div_ceil(INT16_TILE_ROWS) * INT16_TILE_ROWS;
        let mut rounded = vec![0i16; padded_rows * inputs];
        let mut row_scales = vec![0.0f32; padded_rows];
        for row in 0..row_count {
            row_scales[row] = round_row_to_int16(&input[row * inputs..(row + 1) * inputs], &mut rounded[row * inputs..(row + 1) * inputs]);
        }
        let rounded_row = |row: usize| &rounded[row * inputs..(row + 1) * inputs];
        let weights_of = |column: usize| &self.int16_weights[column * inputs..(column + 1) * inputs];
        let leftover_start = row_count / INT16_TILE_ROWS * INT16_TILE_ROWS;
        let rows_in_tiles = if row_count - leftover_start > INT16_TILE_COLUMNS { padded_rows } else { leftover_start };
        for panel_start in panels.map(|panel| panel * PANEL_WIDTH) {
            let panel_end = self.outputs.min(panel_start + PANEL_WIDTH);
            let mut tile_start = 0;
            while tile_start < rows_in_tiles {
                let tile = [rounded_row(tile_start), rounded_row(tile_start + 1), rounded_row(tile_start + 2), rounded_row(tile_start + 3)];
                let mut first_column = panel_start;
                while first_column < panel_end {
                    let sums = exact_tile(tile, weights_of(first_column), weights_of(first_column + 1));
                    for row in 0..INT16_TILE_ROWS.min(row_count - tile_start) {
                        for offset in 0..INT16_TILE_COLUMNS {
                            let column = first_column + offset;
                            if column < self.outputs {
                                let scale = row_scales[tile_start + row] * self.int16_weight_scales[column];
                                let value = sums[row * INT16_TILE_COLUMNS + offset] as f32 * scale + self.padded_bias[column];
                                output[(tile_start + row) * self.outputs + column] = value;
                            }
                        }
                    }
                    first_column += INT16_TILE_COLUMNS;
                }
                tile_start += INT16_TILE_ROWS;
            }
            if rows_in_tiles < row_count {
                for first_column in (panel_start..panel_end).step_by(INT16_TILE_ROWS) {
                    let tile = [weights_of(first_column), weights_of(first_column + 1), weights_of(first_column + 2), weights_of(first_column + 3)];
                    let sums = exact_tile(tile, rounded_row(leftover_start), rounded_row(leftover_start + 1));
                    for row in leftover_start..row_count {
                        for column in first_column..self.outputs.min(first_column + INT16_TILE_ROWS) {
                            let scale = row_scales[row] * self.int16_weight_scales[column];
                            let sum = sums[(column - first_column) * INT16_TILE_COLUMNS + row - leftover_start];
                            output[row * self.outputs + column] = sum as f32 * scale + self.padded_bias[column];
                        }
                    }
                }
            }
        }
    }
}

#[inline(always)]
fn exact_tile(rows: [&[i16]; INT16_TILE_ROWS], left: &[i16], right: &[i16]) -> [i64; INT16_TILE_ROWS * INT16_TILE_COLUMNS] {
    let inputs = left.len();
    let mut sums = [0i64; INT16_TILE_ROWS * INT16_TILE_COLUMNS];
    let mut chunk_start = 0;
    while chunk_start < inputs {
        let chunk = chunk_start..inputs.min(chunk_start + INPUTS_PER_EXACT_I32_SUM);
        let chunk_sums = int16_tile([&rows[0][chunk.clone()], &rows[1][chunk.clone()], &rows[2][chunk.clone()], &rows[3][chunk.clone()]], &left[chunk.clone()], &right[chunk.clone()]);
        for (total, chunk_sum) in sums.iter_mut().zip(chunk_sums) {
            *total += chunk_sum as i64;
        }
        chunk_start = chunk.end;
    }
    sums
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

fn int16_tile(rows: [&[i16]; INT16_TILE_ROWS], left_weights: &[i16], right_weights: &[i16]) -> [i32; INT16_TILE_ROWS * INT16_TILE_COLUMNS] {
    let inputs = rows[0].len();
    let [row0, row1, row2, row3] = rows.map(|row| &row[..inputs]);
    let (left_weights, right_weights) = (&left_weights[..inputs], &right_weights[..inputs]);
    let (mut left0, mut left1, mut left2, mut left3) = (0i32, 0i32, 0i32, 0i32);
    let (mut right0, mut right1, mut right2, mut right3) = (0i32, 0i32, 0i32, 0i32);
    for input in 0..inputs {
        let (left_weight, right_weight) = (left_weights[input] as i32, right_weights[input] as i32);
        let (value0, value1, value2, value3) = (row0[input] as i32, row1[input] as i32, row2[input] as i32, row3[input] as i32);
        left0 = left0.wrapping_add(value0.wrapping_mul(left_weight));
        right0 = right0.wrapping_add(value0.wrapping_mul(right_weight));
        left1 = left1.wrapping_add(value1.wrapping_mul(left_weight));
        right1 = right1.wrapping_add(value1.wrapping_mul(right_weight));
        left2 = left2.wrapping_add(value2.wrapping_mul(left_weight));
        right2 = right2.wrapping_add(value2.wrapping_mul(right_weight));
        left3 = left3.wrapping_add(value3.wrapping_mul(left_weight));
        right3 = right3.wrapping_add(value3.wrapping_mul(right_weight));
    }
    [left0, right0, left1, right1, left2, right2, left3, right3]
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
            assert_matches_plain_sum(6, 20, 9, precision);
            assert_matches_plain_sum(2, 33, 1100, precision);
        }
    }

    #[test]
    fn a_row_gets_the_same_bits_alone_and_among_any_number_of_rows() {
        let (outputs, inputs) = (37, 21);
        let weight: Vec<f32> = (0..outputs * inputs).map(|index| ((index * 5 % 11) as f32 - 5.0) * 0.05).collect();
        let bias: Vec<f32> = (0..outputs).map(|output| output as f32 * 0.01).collect();
        let layer = Linear::with_precision(&weight, &bias, outputs, inputs, Precision::Int16);
        for rows in 1..=9 {
            let input: Vec<f32> = (0..rows * inputs).map(|index| ((index * 7 % 13) as f32 - 6.0) * 0.1).collect();
            let together = layer.apply(&input);
            for (row, alone) in input.chunks(inputs).map(|row| layer.apply(row)).enumerate() {
                assert_eq!(&together[row * outputs..(row + 1) * outputs], &alone[..], "row {row} of {rows}");
            }
        }
    }

    #[test]
    fn every_member_of_a_team_gets_the_same_bits() {
        let (rows, outputs, inputs) = (6, 70, 12);
        let input: Vec<f32> = (0..rows * inputs).map(|index| ((index * 7 % 13) as f32 - 6.0) * 0.1).collect();
        let weight: Vec<f32> = (0..outputs * inputs).map(|index| ((index * 5 % 11) as f32 - 5.0) * 0.05).collect();
        let bias: Vec<f32> = (0..outputs).map(|output| output as f32 * 0.01).collect();
        for precision in [Precision::F32, Precision::Int16] {
            let layer = Linear::with_precision(&weight, &bias, outputs, inputs, precision);
            let first = layer.apply(&input);
            for member in 1..4 {
                assert_eq!(layer.apply_as_member(&input, member, 4), first, "member {member}, {precision:?}");
            }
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

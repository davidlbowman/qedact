use std::simd::{f32x8, StdFloat};

pub const LANES: usize = 8;
pub const PANEL_WIDTH: usize = 16;
pub const TILE_ROWS: usize = 6;

type PanelRow = (f32x8, f32x8);

fn panel_row(values: &[f32]) -> PanelRow {
    (f32x8::from_slice(&values[..LANES]), f32x8::from_slice(&values[LANES..PANEL_WIDTH]))
}

fn add_scaled(sums: PanelRow, value: f32, weights: PanelRow) -> PanelRow {
    let value = f32x8::splat(value);
    (value.mul_add(weights.0, sums.0), value.mul_add(weights.1, sums.1))
}

pub fn multiply_tile(rows: [&[f32]; TILE_ROWS], panel: &[f32], start: &[f32]) -> [[f32; PANEL_WIDTH]; TILE_ROWS] {
    let inputs = rows[0].len();
    let [row0, row1, row2, row3, row4, row5] = rows.map(|row| &row[..inputs]);
    let [mut sums0, mut sums1, mut sums2, mut sums3, mut sums4, mut sums5] = [panel_row(start); TILE_ROWS];
    for input in 0..inputs {
        let first_weight = input * PANEL_WIDTH;
        let weights = panel_row(&panel[first_weight..first_weight + PANEL_WIDTH]);
        sums0 = add_scaled(sums0, row0[input], weights);
        sums1 = add_scaled(sums1, row1[input], weights);
        sums2 = add_scaled(sums2, row2[input], weights);
        sums3 = add_scaled(sums3, row3[input], weights);
        sums4 = add_scaled(sums4, row4[input], weights);
        sums5 = add_scaled(sums5, row5[input], weights);
    }
    [sums0, sums1, sums2, sums3, sums4, sums5].map(|(left, right)| {
        let mut product = [0.0f32; PANEL_WIDTH];
        left.copy_to_slice(&mut product[..LANES]);
        right.copy_to_slice(&mut product[LANES..]);
        product
    })
}

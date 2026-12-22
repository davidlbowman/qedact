use std::simd::{f32x8, StdFloat};

const LANES: usize = 8;
const PANEL_WIDTH: usize = 16;
const TILE_ROWS: usize = 6;
const INNER_BLOCK: usize = 256;

pub struct PackedColumns {
    inner: usize,
    columns: usize,
    panels: Vec<f32>,
}

impl PackedColumns {
    pub fn from_row_major(matrix: &[f32], inner: usize, columns: usize, threads: usize) -> PackedColumns {
        PackedColumns::pack(inner, columns, threads, |row, first_column, width, destination| {
            destination.copy_from_slice(&matrix[row * columns + first_column..row * columns + first_column + width]);
        })
    }

    pub fn from_transposed(matrix: &[f32], columns: usize, inner: usize, threads: usize) -> PackedColumns {
        PackedColumns::pack(inner, columns, threads, |row, first_column, width, destination| {
            for offset in 0..width {
                destination[offset] = matrix[(first_column + offset) * inner + row];
            }
        })
    }

    fn pack<F: Fn(usize, usize, usize, &mut [f32]) + Sync>(inner: usize, columns: usize, threads: usize, copy_row: F) -> PackedColumns {
        let panel_count = columns.div_ceil(PANEL_WIDTH);
        let mut panels = vec![0.0f32; panel_count * inner * PANEL_WIDTH];
        if inner > 0 {
            for_each_row_block(&mut panels, inner * PANEL_WIDTH, threads, |first_panel, block| {
                for (offset, panel) in block.chunks_mut(inner * PANEL_WIDTH).enumerate() {
                    let first_column = (first_panel + offset) * PANEL_WIDTH;
                    let width = PANEL_WIDTH.min(columns - first_column);
                    for row in 0..inner {
                        copy_row(row, first_column, width, &mut panel[row * PANEL_WIDTH..row * PANEL_WIDTH + width]);
                    }
                }
            });
        }
        PackedColumns { inner, columns, panels }
    }

    fn panel(&self, index: usize) -> &[f32] {
        &self.panels[index * self.inner * PANEL_WIDTH..(index + 1) * self.inner * PANEL_WIDTH]
    }
}

pub fn transpose(matrix: &[f32], rows: usize, columns: usize, threads: usize) -> Vec<f32> {
    let mut transposed = vec![0.0f32; rows * columns];
    if rows > 0 {
        for_each_row_block(&mut transposed, rows, threads, |first_column, block| {
            for (offset, transposed_row) in block.chunks_mut(rows).enumerate() {
                let column = first_column + offset;
                for row in 0..rows {
                    transposed_row[row] = matrix[row * columns + column];
                }
            }
        });
    }
    transposed
}

pub fn multiply(left: &[f32], rows: usize, right: &PackedColumns, output: &mut [f32], accumulate: bool, threads: usize) {
    let (inner, columns) = (right.inner, right.columns);
    if !accumulate {
        output[..rows * columns].fill(0.0);
    }
    if rows == 0 || columns == 0 || inner == 0 {
        return;
    }
    let tiles = rows.div_ceil(TILE_ROWS);
    let rows_per_thread = tiles.div_ceil(threads.clamp(1, tiles)) * TILE_ROWS;
    if threads <= 1 {
        return multiply_block(&left[..rows * inner], inner, right, &mut output[..rows * columns], columns);
    }
    let blocks = left[..rows * inner].chunks(rows_per_thread * inner).zip(output[..rows * columns].chunks_mut(rows_per_thread * columns));
    std::thread::scope(|scope| {
        for (left_block, output_block) in blocks {
            scope.spawn(move || multiply_block(left_block, inner, right, output_block, columns));
        }
    });
}

fn multiply_block(left: &[f32], inner: usize, right: &PackedColumns, output: &mut [f32], columns: usize) {
    let rows = left.len() / inner;
    let zeros = vec![0.0f32; INNER_BLOCK];
    let mut block_start = 0;
    while block_start < inner {
        let block_end = inner.min(block_start + INNER_BLOCK);
        for panel_index in 0..columns.div_ceil(PANEL_WIDTH) {
            let panel = &right.panel(panel_index)[block_start * PANEL_WIDTH..block_end * PANEL_WIDTH];
            let first_column = panel_index * PANEL_WIDTH;
            let width = PANEL_WIDTH.min(columns - first_column);
            let mut tile_start = 0;
            while tile_start < rows {
                let tile_rows = TILE_ROWS.min(rows - tile_start);
                let row = |offset: usize| -> &[f32] {
                    if offset < tile_rows {
                        let start = (tile_start + offset) * inner;
                        &left[start + block_start..start + block_end]
                    } else {
                        &zeros[..block_end - block_start]
                    }
                };
                let tile = [row(0), row(1), row(2), row(3), row(4), row(5)];
                let target = &mut output[tile_start * columns + first_column..];
                accumulate_tile(tile, panel, target, columns, tile_rows, width);
                tile_start += TILE_ROWS;
            }
        }
        block_start = block_end;
    }
}

fn accumulate_tile(rows: [&[f32]; TILE_ROWS], panel: &[f32], target: &mut [f32], stride: usize, tile_rows: usize, width: usize) {
    let [a0, a1, a2, a3, a4, a5] = rows;
    let length = a0.len();
    let (a1, a2, a3, a4, a5) = (&a1[..length], &a2[..length], &a3[..length], &a4[..length], &a5[..length]);
    let zero = f32x8::splat(0.0);
    let (mut c00, mut c01, mut c10, mut c11, mut c20, mut c21) = (zero, zero, zero, zero, zero, zero);
    let (mut c30, mut c31, mut c40, mut c41, mut c50, mut c51) = (zero, zero, zero, zero, zero, zero);
    for p in 0..length {
        let weights = &panel[p * PANEL_WIDTH..p * PANEL_WIDTH + PANEL_WIDTH];
        let w0 = f32x8::from_slice(&weights[0..LANES]);
        let w1 = f32x8::from_slice(&weights[LANES..PANEL_WIDTH]);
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
        let destination = &mut target[row * stride..row * stride + width];
        for (value, sum) in destination.iter_mut().zip(&panel_row[..width]) {
            *value += sum;
        }
    }
}

pub fn for_each_row_block<F: Fn(usize, &mut [f32]) + Sync>(values: &mut [f32], row_width: usize, threads: usize, work: F) {
    let rows = values.len() / row_width.max(1);
    if rows == 0 {
        return;
    }
    if threads <= 1 {
        return work(0, values);
    }
    let rows_per_thread = rows.div_ceil(threads.clamp(1, rows));
    let work = &work;
    std::thread::scope(|scope| {
        for (block, chunk) in values.chunks_mut(rows_per_thread * row_width).enumerate() {
            scope.spawn(move || work(block * rows_per_thread, chunk));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_product(left: &[f32], right: &[f32], rows: usize, inner: usize, columns: usize) -> Vec<f32> {
        let mut product = vec![0.0f32; rows * columns];
        for row in 0..rows {
            for column in 0..columns {
                let mut sum = 0.0f64;
                for k in 0..inner {
                    sum += left[row * inner + k] as f64 * right[k * columns + column] as f64;
                }
                product[row * columns + column] = sum as f32;
            }
        }
        product
    }

    fn sample(count: usize, seed: usize) -> Vec<f32> {
        (0..count).map(|i| (((i * 7919 + seed * 104729) % 2003) as f32 / 1001.0) - 1.0).collect()
    }

    #[test]
    fn multiplies_like_the_plain_sum_for_any_shape_and_thread_count() {
        for &(rows, inner, columns, threads) in &[(1, 1, 1, 1), (7, 5, 17, 3), (13, 300, 33, 4), (64, 600, 48, 12), (5, 3, 70, 8)] {
            let left = sample(rows * inner, 1);
            let right = sample(inner * columns, 2);
            let expected = plain_product(&left, &right, rows, inner, columns);
            let mut found = vec![0.0f32; rows * columns];
            multiply(&left, rows, &PackedColumns::from_row_major(&right, inner, columns, threads), &mut found, false, threads);
            let transposed = transpose(&right, inner, columns, threads);
            let mut from_transposed = vec![1.0f32; rows * columns];
            multiply(&left, rows, &PackedColumns::from_transposed(&transposed, columns, inner, threads), &mut from_transposed, false, threads);
            for ((found, transposed), wanted) in found.iter().zip(&from_transposed).zip(&expected) {
                assert!((found - wanted).abs() < 1e-3 && (transposed - wanted).abs() < 1e-3, "{rows}x{inner}x{columns}: {found} {transposed} {wanted}");
            }
        }
    }

    #[test]
    fn accumulates_onto_what_is_there() {
        let mut output = vec![1.0f32; 4];
        multiply(&[1.0, 2.0], 2, &PackedColumns::from_row_major(&[3.0, 4.0], 1, 2, 2), &mut output, true, 2);
        assert_eq!(output, vec![4.0, 5.0, 7.0, 9.0]);
    }

    #[test]
    fn row_blocks_cover_every_row_once() {
        let mut values = vec![0.0f32; 21];
        for_each_row_block(&mut values, 3, 4, |first_row, block| {
            for (offset, row) in block.chunks_mut(3).enumerate() {
                row.fill((first_row + offset) as f32);
            }
        });
        assert_eq!(values.chunks(3).map(|row| row[2]).collect::<Vec<_>>(), (0..7).map(|row| row as f32).collect::<Vec<_>>());
    }
}

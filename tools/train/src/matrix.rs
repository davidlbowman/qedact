use ner::tile::{multiply_tile, PANEL_WIDTH, TILE_ROWS};

const INNER_BLOCK: usize = 256;
const NO_BIAS: [f32; PANEL_WIDTH] = [0.0; PANEL_WIDTH];
const ZEROS: [f32; INNER_BLOCK] = [0.0; INNER_BLOCK];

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

    fn pack<CopyRow: Fn(usize, usize, usize, &mut [f32]) + Sync>(inner: usize, columns: usize, threads: usize, copy_row: CopyRow) -> PackedColumns {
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
    let mut block_start = 0;
    while block_start < inner {
        let block_end = inner.min(block_start + INNER_BLOCK);
        for panel_index in 0..columns.div_ceil(PANEL_WIDTH) {
            let panel = &right.panel(panel_index)[block_start * PANEL_WIDTH..block_end * PANEL_WIDTH];
            let first_column = panel_index * PANEL_WIDTH;
            let width = PANEL_WIDTH.min(columns - first_column);
            for tile_start in (0..rows).step_by(TILE_ROWS) {
                let row = |row: usize| if row < rows { &left[row * inner + block_start..row * inner + block_end] } else { &ZEROS[..block_end - block_start] };
                let products = multiply_tile(std::array::from_fn(|offset| row(tile_start + offset)), panel, &NO_BIAS);
                for (row, product) in (tile_start..rows).zip(products) {
                    let start = row * columns + first_column;
                    add_in_place(&mut output[start..start + width], &product);
                }
            }
        }
        block_start = block_end;
    }
}

pub fn add_in_place(target: &mut [f32], addend: &[f32]) {
    for (value, addition) in target.iter_mut().zip(addend) {
        *value += addition;
    }
}

pub fn for_each_row_block<Work: Fn(usize, &mut [f32]) + Sync>(values: &mut [f32], row_width: usize, threads: usize, work: Work) {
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
                for middle in 0..inner {
                    sum += left[row * inner + middle] as f64 * right[middle * columns + column] as f64;
                }
                product[row * columns + column] = sum as f32;
            }
        }
        product
    }

    fn sample(count: usize, seed: usize) -> Vec<f32> {
        (0..count).map(|index| (((index * 7919 + seed * 104729) % 2003) as f32 / 1001.0) - 1.0).collect()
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

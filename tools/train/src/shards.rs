use crate::matrix::for_each_row_block;
use crate::network::{Network, PackedWeights, Sequence, Tally};
use crate::weights::Weights;

const SHARDS: usize = 8;

pub struct ShardGradients {
    buffers: Vec<Vec<f32>>,
}

impl ShardGradients {
    pub fn new(parameter_count: usize) -> ShardGradients {
        ShardGradients { buffers: (0..SHARDS).map(|_| vec![0.0; parameter_count]).collect() }
    }

    pub fn accumulate(&mut self, weights: &Weights, sequences: &[Sequence], token_weight: f32, gradients: &mut [f32], threads: usize) -> Tally {
        let shards = balanced_shards(sequences);
        let threads_per_shard = threads.div_ceil(shards.len().max(1)).max(1);
        let packed = &PackedWeights::new(weights, threads);
        let tallies: Vec<Tally> = std::thread::scope(|scope| {
            let handles: Vec<_> = shards
                .iter()
                .zip(self.buffers.iter_mut())
                .map(|(shard, buffer)| {
                    scope.spawn(move || {
                        buffer.fill(0.0);
                        Network::new(weights, packed, threads_per_shard).accumulate_gradients(shard, token_weight, buffer)
                    })
                })
                .collect();
            handles.into_iter().map(|handle| handle.join().unwrap()).collect()
        });
        let used = &self.buffers[..shards.len()];
        for_each_row_block(gradients, 1, threads, |start, block| {
            for buffer in used {
                for (total, addend) in block.iter_mut().zip(&buffer[start..]) {
                    *total += addend;
                }
            }
        });
        let mut tally = Tally::default();
        tallies.into_iter().for_each(|shard_tally| tally.add(shard_tally));
        tally
    }
}

fn balanced_shards(sequences: &[Sequence]) -> Vec<Vec<Sequence>> {
    let mut longest_first: Vec<&Sequence> = sequences.iter().collect();
    longest_first.sort_by_key(|sequence| std::cmp::Reverse(sequence.ids.len()));
    let mut shards: Vec<(usize, Vec<Sequence>)> = (0..SHARDS.min(sequences.len())).map(|_| (0, Vec::new())).collect();
    for sequence in longest_first {
        if let Some((tokens, shard)) = shards.iter_mut().min_by_key(|(tokens, _)| *tokens) {
            *tokens += sequence.ids.len();
            shard.push(sequence.clone());
        }
    }
    shards.into_iter().map(|(_, shard)| shard).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shards_hold_every_sequence_and_about_as_many_tokens() {
        let sequences: Vec<Sequence> = (1..=20).map(|length| Sequence { ids: vec![length; length as usize], labels: vec![0; length as usize] }).collect();
        let shards = balanced_shards(&sequences);
        let tokens: Vec<usize> = shards.iter().map(|shard| shard.iter().map(|sequence| sequence.ids.len()).sum()).collect();
        assert_eq!(tokens.iter().sum::<usize>(), 210);
        assert!(tokens.iter().max().unwrap() - tokens.iter().min().unwrap() <= 5, "{tokens:?}");
        assert!(balanced_shards(&[]).is_empty());
    }
}

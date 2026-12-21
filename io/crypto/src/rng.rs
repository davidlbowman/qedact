use crate::chacha::keystream_block;
use std::cell::RefCell;

const SEED_SIZE: usize = 32;
const RESEED_AFTER_BYTES: usize = 1 << 20;
const MAX_KERNEL_REFUSALS: usize = 1000;

fn kernel_seed() -> [u8; SEED_SIZE] {
    let mut seed = [0u8; SEED_SIZE];
    let mut filled = 0;
    let mut refusals = 0;
    while filled < SEED_SIZE {
        let mut chunk = [0u8; SEED_SIZE];
        let received = std::os::linux::getrandom(&mut chunk, 0);
        if received > 0 {
            let take = (received as usize).min(SEED_SIZE - filled);
            seed[filled..filled + take].copy_from_slice(&chunk[..take]);
            filled += take;
        } else {
            refusals += 1;
            if refusals > MAX_KERNEL_REFUSALS {
                panic!("getrandom failed");
            }
        }
    }
    seed
}

struct ForwardSecureGenerator {
    key: [u8; SEED_SIZE],
    bytes_since_seed: usize,
    seeded_in_process: u32,
}

impl ForwardSecureGenerator {
    fn new(seed: [u8; SEED_SIZE], process: u32) -> ForwardSecureGenerator {
        ForwardSecureGenerator { key: seed, bytes_since_seed: 0, seeded_in_process: process }
    }

    fn fill(&mut self, output: &mut [u8], process: u32) {
        let is_forked_copy = process != self.seeded_in_process;
        if is_forked_copy || self.bytes_since_seed > RESEED_AFTER_BYTES {
            let fresh = kernel_seed();
            for i in 0..SEED_SIZE {
                self.key[i] ^= fresh[i];
            }
            self.bytes_since_seed = 0;
            self.seeded_in_process = process;
        }
        let nonce = [0u8; 12];
        let next_key = keystream_block(&self.key, 0, &nonce);
        let mut counter = 1u32;
        for chunk in output.chunks_mut(64) {
            let block = keystream_block(&self.key, counter, &nonce);
            chunk.copy_from_slice(&block[..chunk.len()]);
            counter = counter.wrapping_add(1);
        }
        self.key.copy_from_slice(&next_key[..SEED_SIZE]);
        self.bytes_since_seed += output.len();
    }
}

thread_local! {
    static GENERATOR: RefCell<Option<ForwardSecureGenerator>> = RefCell::new(None);
}

pub fn fill(output: &mut [u8]) {
    GENERATOR.with(|cell| {
        let mut slot = cell.borrow_mut();
        let process = std::process::id();
        slot.get_or_insert_with(|| ForwardSecureGenerator::new(kernel_seed(), process)).fill(output, process);
    });
}

pub fn random_bytes(length: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; length];
    fill(&mut bytes);
    bytes
}

#[cfg(test)]
mod tests {
    use super::ForwardSecureGenerator;

    fn output_after_one_fill(generator: &mut ForwardSecureGenerator, process: u32) -> [u8; 64] {
        let mut output = [0u8; 64];
        generator.fill(&mut output, process);
        output
    }

    #[test]
    fn a_forked_copy_reseeds_instead_of_repeating_its_parent() {
        let mut parent = ForwardSecureGenerator::new([7; 32], 100);
        let mut forked_child = ForwardSecureGenerator::new([7; 32], 100);
        assert_eq!(output_after_one_fill(&mut parent, 100), output_after_one_fill(&mut forked_child, 100));
        assert_ne!(output_after_one_fill(&mut parent, 100), output_after_one_fill(&mut forked_child, 101));
    }

    #[test]
    fn each_fill_moves_the_key_on() {
        let mut generator = ForwardSecureGenerator::new([7; 32], 100);
        assert_ne!(output_after_one_fill(&mut generator, 100), output_after_one_fill(&mut generator, 100));
    }
}

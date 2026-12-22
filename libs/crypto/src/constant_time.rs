pub fn equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut difference = 0u8;
    for i in 0..a.len() {
        difference |= a[i] ^ b[i];
    }
    let difference = difference as u32;
    ((difference.wrapping_sub(1) >> 8) & 1) == 1
}

pub fn equal_mask(a: u64, b: u64) -> u64 {
    nonzero_bit(a ^ b).wrapping_sub(1)
}

pub(crate) fn nonzero_bit(word: u64) -> u64 {
    (word | word.wrapping_neg()) >> 63
}

pub(crate) fn lookup<T: Clone>(table: &[T], index: u64, select: impl Fn(u64, &T, &T) -> T) -> T {
    let mut chosen = table[0].clone();
    for (position, entry) in table.iter().enumerate() {
        chosen = select(equal_mask(position as u64, index), entry, &chosen);
    }
    chosen
}

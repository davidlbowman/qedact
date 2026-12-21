pub fn wipe<Value: Copy + Default>(values: &mut [Value]) {
    for value in values.iter_mut() {
        *value = Value::default();
    }
    std::hint::black_box(&*values);
}

#[cfg(test)]
mod tests {
    use super::wipe;

    #[test]
    fn wiping_zeroes_every_value() {
        let mut bytes = [0x5au8; 32];
        wipe(&mut bytes);
        assert_eq!(bytes, [0u8; 32]);
        let mut words = vec![u64::MAX; 4];
        wipe(&mut words);
        assert_eq!(words, vec![0u64; 4]);
    }
}

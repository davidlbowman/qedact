const GOLDEN_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";
const LOWERCASE_ALPHANUMERICS: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";

pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(state: u64) -> SplitMix64 {
        SplitMix64 { state }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN_GAMMA);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        self.next_u64() % bound
    }

    pub fn between(&mut self, low: u64, high_inclusive: u64) -> u64 {
        low + self.below(high_inclusive - low + 1)
    }

    pub fn chance(&mut self, probability: f64) -> bool {
        ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64) < probability
    }

    pub fn percent_chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'items, Item>(&mut self, items: &'items [Item]) -> &'items Item {
        &items[self.below(items.len() as u64) as usize]
    }

    pub fn shuffle<Item>(&mut self, items: &mut [Item]) {
        for last in (1..items.len()).rev() {
            let chosen = self.below(last as u64 + 1) as usize;
            items.swap(last, chosen);
        }
    }

    pub fn digits(&mut self, count: usize) -> String {
        (0..count).map(|_| (b'0' + self.below(10) as u8) as char).collect()
    }

    pub fn number(&mut self, digit_count: usize) -> String {
        let mut number = String::with_capacity(digit_count);
        number.push((b'1' + self.below(9) as u8) as char);
        number.push_str(&self.digits(digit_count - 1));
        number
    }

    pub fn uppercase_letters(&mut self, count: usize) -> String {
        (0..count).map(|_| (b'A' + self.below(26) as u8) as char).collect()
    }

    pub fn hex_digits(&mut self, count: usize) -> String {
        (0..count).map(|_| *self.pick(HEX_DIGITS) as char).collect()
    }

    pub fn lowercase_alphanumerics(&mut self, count: usize) -> String {
        (0..count).map(|_| *self.pick(LOWERCASE_ALPHANUMERICS) as char).collect()
    }

    pub fn uuid(&mut self) -> String {
        format!(
            "{}-{}-4{}-{}{}-{}",
            self.hex_digits(8),
            self.hex_digits(4),
            self.hex_digits(3),
            self.pick(&["8", "9", "a", "b"]),
            self.hex_digits(3),
            self.hex_digits(12)
        )
    }

    pub fn time_of_day(&mut self) -> String {
        format!("{:02}:{:02}:{:02}", self.below(24), self.below(60), self.below(60))
    }

    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next_u64() as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::SplitMix64;

    #[test]
    fn a_shuffle_keeps_every_item_and_follows_the_seed() {
        let mut first: Vec<u32> = (0..50).collect();
        let mut second = first.clone();
        SplitMix64::new(9).shuffle(&mut first);
        SplitMix64::new(9).shuffle(&mut second);
        assert_eq!(first, second);
        assert_ne!(first, (0..50).collect::<Vec<u32>>());
        first.sort_unstable();
        assert_eq!(first, (0..50).collect::<Vec<u32>>());
    }

    #[test]
    fn matches_the_reference_splitmix64_sequence() {
        let mut random = SplitMix64::new(1234567);
        assert_eq!(random.next_u64(), 6457827717110365317);
        assert_eq!(random.next_u64(), 3203168211198807973);
    }

    #[test]
    fn the_same_state_gives_the_same_draws() {
        let draws = |state| {
            let mut random = SplitMix64::new(state);
            (random.digits(8), random.hex_digits(8), random.between(5, 9))
        };
        assert_eq!(draws(7), draws(7));
    }

    #[test]
    fn numbers_never_start_with_zero() {
        let mut random = SplitMix64::new(0);
        for _ in 0..200 {
            assert!(!random.number(3).starts_with('0'));
        }
    }

    #[test]
    fn uuids_are_version_four() {
        let uuid = SplitMix64::new(3).uuid();
        let lengths: Vec<usize> = uuid.split('-').map(str::len).collect();
        assert_eq!(lengths, vec![8, 4, 4, 4, 12]);
        assert_eq!(uuid.as_bytes()[14], b'4');
        assert!(b"89ab".contains(&uuid.as_bytes()[19]));
    }

    #[test]
    fn below_zero_is_zero() {
        assert_eq!(SplitMix64::new(9).below(0), 0);
    }
}

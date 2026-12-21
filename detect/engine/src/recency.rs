use std::collections::HashMap;

pub fn forget_least_recent_half<T>(entries: &mut HashMap<String, T>, last_used: impl Fn(&T) -> u64) {
    let mut stamps: Vec<u64> = entries.values().map(&last_used).collect();
    if stamps.is_empty() {
        return;
    }
    stamps.sort_unstable();
    let median = stamps[stamps.len() / 2];
    entries.retain(|_, entry| last_used(entry) > median);
}

pub struct RecentCache<V: Clone> {
    capacity: usize,
    clock: u64,
    entries: HashMap<String, (V, u64)>,
}

impl<V: Clone> RecentCache<V> {
    pub fn new(capacity: usize) -> RecentCache<V> {
        RecentCache { capacity, clock: 0, entries: HashMap::new() }
    }

    pub fn get(&mut self, key: &str) -> Option<V> {
        self.clock += 1;
        let clock = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.1 = clock;
        Some(entry.0.clone())
    }

    pub fn put(&mut self, key: &str, value: V) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() >= self.capacity {
            forget_least_recent_half(&mut self.entries, |entry| entry.1);
        }
        self.clock += 1;
        self.entries.insert(key.to_string(), (value, self.clock));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::RecentCache;

    #[test]
    fn a_full_cache_forgets_the_least_recently_used_half() {
        let mut cache: RecentCache<u8> = RecentCache::new(4);
        for key in ["a", "b", "c", "d"] {
            cache.put(key, 0);
        }
        assert!(cache.get("a").is_some());
        cache.put("e", 0);
        assert!(cache.get("a").is_some() && cache.get("e").is_some());
        assert!(cache.get("b").is_none());
    }
}

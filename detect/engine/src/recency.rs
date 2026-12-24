use std::collections::HashMap;

pub fn median_stamp(stamps: impl Iterator<Item = u64>) -> Option<u64> {
    let mut stamps: Vec<u64> = stamps.collect();
    if stamps.is_empty() {
        return None;
    }
    stamps.sort_unstable();
    Some(stamps[stamps.len() / 2])
}

pub fn forget_least_recent_half<Key, Entry>(entries: &mut HashMap<Key, Entry>, last_used: impl Fn(&Entry) -> u64) {
    if let Some(median) = median_stamp(entries.values().map(&last_used)) {
        entries.retain(|_, entry| last_used(entry) > median);
    }
}

pub struct RecentCache<Value> {
    capacity: usize,
    clock: u64,
    entries: HashMap<String, (Value, u64)>,
}

impl<Value> RecentCache<Value> {
    pub fn new(capacity: usize) -> RecentCache<Value> {
        RecentCache { capacity, clock: 0, entries: HashMap::new() }
    }

    pub fn get(&mut self, key: &str) -> Option<&Value> {
        self.clock += 1;
        let clock = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.1 = clock;
        Some(&entry.0)
    }

    pub fn put(&mut self, key: &str, value: Value) {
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

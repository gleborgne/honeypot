//! Bounded projections. Only the journal owns durable data.

use std::{collections::HashMap, hash::Hash};

pub(crate) struct Cache<K, V, const LIMIT: usize> {
    entries: HashMap<K, (u64, V)>,
    clock: u64,
}

impl<K, V, const LIMIT: usize> Default for Cache<K, V, LIMIT> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
        }
    }
}

impl<K: Clone + Eq + Hash, V, const LIMIT: usize> Cache<K, V, LIMIT> {
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let (used, value) = self.entries.get_mut(key)?;
        self.clock += 1;
        *used = self.clock;
        Some(value)
    }

    pub fn remove(&mut self, key: &K) {
        self.entries.remove(key);
    }

    pub fn insert(&mut self, key: K, value: V) {
        self.clock += 1;
        self.entries.insert(key, (self.clock, value));
        if self.entries.len() > LIMIT {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .expect("the cache exceeded its capacity")
                .0
                .clone();
            self.remove(&oldest);
        }
    }

    pub fn slot(&mut self, key: &K) -> V
    where
        V: Default + Clone,
    {
        if let Some(value) = self.get(key) {
            return value.clone();
        }
        let value = V::default();
        self.insert(key.clone(), value.clone());
        value
    }
}

#[test]
fn eviction_drops_only_the_least_recently_used_slot() {
    use std::sync::Arc;
    let mut cache = Cache::<u32, Arc<Vec<u8>>, 2>::default();
    let first = Arc::downgrade(&cache.slot(&1));
    let second = Arc::downgrade(&cache.slot(&2));
    cache.slot(&1);
    cache.slot(&3);
    assert!(first.upgrade().is_some());
    assert!(second.upgrade().is_none());
    assert!(cache.get(&2).is_none());
    assert!(cache.slot(&2).is_empty());
}

//! A cache of a fixed size that forgets what was used longest ago.

use std::collections::HashMap;
use std::hash::Hash;

pub(crate) struct Cache<K, V> {
    most: usize,
    clock: u64,
    held: HashMap<K, (u64, V)>,
}

impl<K: Clone + Eq + Hash, V> Cache<K, V> {
    pub(crate) fn new(most: usize) -> Self {
        Self {
            most: most.max(1),
            clock: 0,
            held: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.held.len()
    }

    pub(crate) fn get(&mut self, key: &K) -> Option<&V> {
        self.clock += 1;
        let clock = self.clock;
        let entry = self.held.get_mut(key)?;
        entry.0 = clock;
        Some(&entry.1)
    }

    pub(crate) fn take(&mut self, key: &K) -> Option<V> {
        self.held.remove(key).map(|(_, value)| value)
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        self.clock += 1;
        self.held.insert(key, (self.clock, value));
        while self.held.len() > self.most {
            let oldest = self
                .held
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else {
                break;
            };
            self.held.remove(&oldest);
        }
    }
}

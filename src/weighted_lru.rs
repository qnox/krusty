//! A least-recently-used cache bounded by the total weight of its entries, not by their count.
//!
//! Entries of one cache can differ by orders of magnitude in what they keep resident (a library's
//! decoded declarations against a one-class jar), so a count cannot say how much memory the cache
//! holds. The caller weighs each entry in bytes with what it knows before building the value; the cache evicts the least recently used entries until the total fits the budget.
//! The entry just inserted or reweighed is never evicted by its own insertion, so one entry larger
//! than the budget is still kept until another is used.

use crate::fx_hash::FxBuildHasher;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

struct Entry<V> {
    value: V,
    used: u64,
    weight: usize,
}

pub struct WeightedLru<K, V> {
    budget: usize,
    total: usize,
    tick: u64,
    entries: HashMap<K, Entry<V>, FxBuildHasher>,
}

impl<K: Eq + Hash + Clone, V> WeightedLru<K, V> {
    /// A cache that keeps at most `budget` total weight, apart from its newest entry.
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            total: 0,
            tick: 0,
            entries: HashMap::default(),
        }
    }

    /// Read `key`, marking it most recently used.
    pub fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.tick += 1;
        let tick = self.tick;
        let entry = self.entries.get_mut(key)?;
        entry.used = tick;
        Some(&entry.value)
    }

    /// Insert (or replace) `key` with `weight`, then evict the least recently used other entries
    /// until the total fits the budget.
    pub fn insert(&mut self, key: K, value: V, weight: usize) {
        self.tick += 1;
        let entry = Entry {
            value,
            used: self.tick,
            weight,
        };
        if let Some(replaced) = self.entries.insert(key.clone(), entry) {
            self.total -= replaced.weight;
        }
        self.total += weight;
        self.evict_except(&key);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The total weight of the entries kept.
    pub fn total_weight(&self) -> usize {
        self.total
    }

    fn evict_except(&mut self, keep: &K) {
        while self.total > self.budget && self.entries.len() > 1 {
            let oldest = self
                .entries
                .iter()
                .filter(|(key, _)| *key != keep)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { return };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.total -= evicted.weight;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WeightedLru;

    #[test]
    fn evicts_least_recently_used_until_the_total_fits() {
        let mut cache = WeightedLru::new(10);
        cache.insert("a", 1, 4);
        cache.insert("b", 2, 4);
        assert_eq!(cache.get("a"), Some(&1));
        cache.insert("c", 3, 4);
        assert_eq!(cache.get("b"), None);
        assert_eq!(cache.get("a"), Some(&1));
        assert_eq!(cache.get("c"), Some(&3));
        assert_eq!(cache.total_weight(), 8);
    }

    #[test]
    fn one_entry_over_the_budget_is_kept_until_another_arrives() {
        let mut cache = WeightedLru::new(10);
        cache.insert("big", 1, 50);
        assert_eq!(cache.get("big"), Some(&1));
        cache.insert("small", 2, 1);
        assert_eq!(cache.get("big"), None);
        assert_eq!(cache.get("small"), Some(&2));
    }

    #[test]
    fn replacing_an_entry_replaces_its_weight() {
        let mut cache = WeightedLru::new(10);
        cache.insert("a", 1, 6);
        cache.insert("a", 2, 2);
        assert_eq!(cache.total_weight(), 2);
        assert_eq!(cache.get("a"), Some(&2));
    }
}

//! Tables of the resolved module index that a fork extends without copying.
//!
//! Pass 1 fills a table as one ordinary collection. Freezing moves that collection behind a
//! shared handle; a fork then holds the handle plus its own small local layer. A source file's
//! Pass 2 publishes its body-local declarations into its fork, so the frozen module is never
//! written after Pass 1 and no file reads what another file's Pass 2 published.
//!
//! [`LayeredMap`], [`LayeredSet`] and [`LayeredVec`] are for the tables Pass 2 writes: a write
//! costs the entry written. [`Shared`] is for a table Pass 2 only reads; writing one through a
//! fork copies the whole table.

use crate::fx_hash::{HashMap, HashSet};
use std::borrow::Borrow;
use std::hash::Hash;
use std::sync::Arc;

/// A map whose frozen entries are shared with every fork and whose later writes are local.
#[derive(Clone, Debug)]
pub(crate) struct LayeredMap<K, V> {
    frozen: Option<Arc<HashMap<K, V>>>,
    local: HashMap<K, V>,
    /// Frozen keys this layer removed. Empty unless a fork removes a frozen entry.
    removed: HashSet<K>,
    /// Local keys that are not also frozen keys.
    added: usize,
}

impl<K, V> Default for LayeredMap<K, V> {
    fn default() -> Self {
        Self {
            frozen: None,
            local: HashMap::default(),
            removed: HashSet::default(),
            added: 0,
        }
    }
}

impl<K: Eq + Hash, V> LayeredMap<K, V> {
    fn frozen_get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let frozen = self.frozen.as_ref()?;
        if !self.removed.is_empty() && self.removed.contains(key) {
            return None;
        }
        frozen.get(key)
    }

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        if !self.local.is_empty() {
            if let Some(value) = self.local.get(key) {
                return Some(value);
            }
        }
        self.frozen_get(key)
    }

    pub(crate) fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.get(key).is_some()
    }

    pub(crate) fn len(&self) -> usize {
        self.frozen.as_ref().map_or(0, |frozen| frozen.len()) - self.removed.len() + self.added
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every entry once: the local layer, then the frozen entries it neither replaced nor removed.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let frozen = self.frozen.iter().flat_map(|frozen| frozen.iter());
        self.local.iter().chain(
            frozen
                .filter(|(key, _)| !self.local.contains_key(*key) && !self.removed.contains(*key)),
        )
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    /// Whether this map has no local layer, so a fork of it shares everything it holds.
    fn is_frozen(&self) -> bool {
        self.local.is_empty() && self.removed.is_empty()
    }

    /// A map sharing this frozen map's entries, with an empty local layer.
    pub(crate) fn fork(&self) -> Self {
        assert!(self.is_frozen(), "only a frozen table forks");
        Self {
            frozen: self.frozen.clone(),
            ..Self::default()
        }
    }
}

impl<K: Clone + Eq + Hash, V: Clone> LayeredMap<K, V> {
    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        // A removed frozen key comes back as a local entry over its frozen one.
        if !self.removed.is_empty() && self.removed.remove(&key) {
            self.local.insert(key, value);
            return None;
        }
        let frozen = self
            .frozen
            .as_ref()
            .and_then(|frozen| frozen.get(&key).cloned());
        match self.local.insert(key, value) {
            Some(previous) => Some(previous),
            None if frozen.is_some() => frozen,
            None => {
                self.added += 1;
                None
            }
        }
    }

    pub(crate) fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        if !self.local.contains_key(key) {
            let frozen = self.frozen.as_ref()?;
            if self.removed.contains(key) {
                return None;
            }
            let (key, value) = frozen.get_key_value(key)?;
            self.local.insert(key.clone(), value.clone());
        }
        self.local.get_mut(key)
    }

    pub(crate) fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let frozen = self
            .frozen
            .as_ref()
            .filter(|_| !self.removed.contains(key))
            .and_then(|frozen| frozen.get_key_value(key))
            .map(|(key, value)| (key.clone(), value.clone()));
        let local = self.local.remove(key);
        match frozen {
            Some((key, value)) => {
                self.removed.insert(key);
                Some(local.unwrap_or(value))
            }
            None => {
                if local.is_some() {
                    self.added -= 1;
                }
                local
            }
        }
    }

    /// Every value, mutably. This lifts each frozen entry into the local layer.
    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        if let Some(frozen) = &self.frozen {
            for (key, value) in frozen.iter() {
                if !self.local.contains_key(key) && !self.removed.contains(key) {
                    self.local.insert(key.clone(), value.clone());
                }
            }
        }
        self.local.values_mut()
    }

    /// Move the local layer into the shared entries, so this map can fork.
    pub(crate) fn freeze(&mut self) {
        if self.is_frozen() {
            return;
        }
        let mut entries = match self.frozen.take() {
            Some(frozen) => Arc::try_unwrap(frozen).unwrap_or_else(|shared| (*shared).clone()),
            None => HashMap::default(),
        };
        for key in self.removed.drain() {
            entries.remove(&key);
        }
        entries.extend(self.local.drain());
        self.added = 0;
        self.frozen = Some(Arc::new(entries));
    }
}

impl<K: Clone + Eq + Hash, V: Clone> Extend<(K, V)> for LayeredMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, entries: I) {
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

impl<K: Clone + Eq + Hash, V: Clone> FromIterator<(K, V)> for LayeredMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        let local: HashMap<K, V> = entries.into_iter().collect();
        Self {
            added: local.len(),
            local,
            ..Self::default()
        }
    }
}

impl<K: Clone + Eq + Hash, V: Clone> From<HashMap<K, V>> for LayeredMap<K, V> {
    fn from(local: HashMap<K, V>) -> Self {
        Self {
            added: local.len(),
            local,
            ..Self::default()
        }
    }
}

impl<K: Eq + Hash, V: PartialEq> PartialEq for LayeredMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get(key) == Some(value))
    }
}

/// A set whose frozen members are shared with every fork and whose later members are local.
#[derive(Clone, Debug)]
pub(crate) struct LayeredSet<K>(LayeredMap<K, ()>);

impl<K: Eq + Hash> PartialEq for LayeredSet<K> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<K> Default for LayeredSet<K> {
    fn default() -> Self {
        Self(LayeredMap::default())
    }
}

impl<K: Clone + Eq + Hash> LayeredSet<K> {
    /// Add `key`; whether it was absent.
    pub(crate) fn insert(&mut self, key: K) -> bool {
        self.0.insert(key, ()).is_none()
    }

    pub(crate) fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0.contains_key(key)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn freeze(&mut self) {
        self.0.freeze();
    }

    pub(crate) fn fork(&self) -> Self {
        Self(self.0.fork())
    }
}

/// A vector whose frozen prefix is shared with every fork. A fork appends locally and replaces a
/// frozen element only in its own layer.
#[derive(Clone, Debug)]
pub(crate) struct LayeredVec<T> {
    frozen: Option<Arc<Vec<T>>>,
    /// Frozen elements this layer changed, by index.
    replaced: HashMap<usize, T>,
    local: Vec<T>,
}

impl<T> Default for LayeredVec<T> {
    fn default() -> Self {
        Self {
            frozen: None,
            replaced: HashMap::default(),
            local: Vec::new(),
        }
    }
}

impl<T> LayeredVec<T> {
    fn frozen_len(&self) -> usize {
        self.frozen.as_ref().map_or(0, |frozen| frozen.len())
    }

    pub(crate) fn len(&self) -> usize {
        self.frozen_len() + self.local.len()
    }

    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        let frozen_len = self.frozen_len();
        if index >= frozen_len {
            return self.local.get(index - frozen_len);
        }
        if !self.replaced.is_empty() {
            if let Some(value) = self.replaced.get(&index) {
                return Some(value);
            }
        }
        self.frozen.as_ref()?.get(index)
    }

    pub(crate) fn push(&mut self, value: T) {
        self.local.push(value);
    }

    /// Every element in index order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        (0..self.len()).filter_map(|index| self.get(index))
    }

    pub(crate) fn fork(&self) -> Self {
        assert!(
            self.local.is_empty() && self.replaced.is_empty(),
            "only a frozen table forks"
        );
        Self {
            frozen: self.frozen.clone(),
            ..Self::default()
        }
    }
}

impl<T: Clone> LayeredVec<T> {
    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        let frozen_len = self.frozen_len();
        if index >= frozen_len {
            return self.local.get_mut(index - frozen_len);
        }
        if !self.replaced.contains_key(&index) {
            let value = self.frozen.as_ref()?.get(index)?.clone();
            self.replaced.insert(index, value);
        }
        self.replaced.get_mut(&index)
    }

    pub(crate) fn freeze(&mut self) {
        if self.local.is_empty() && self.replaced.is_empty() {
            return;
        }
        let mut elements = match self.frozen.take() {
            Some(frozen) => Arc::try_unwrap(frozen).unwrap_or_else(|shared| (*shared).clone()),
            None => Vec::new(),
        };
        for (index, value) in self.replaced.drain() {
            elements[index] = value;
        }
        elements.append(&mut self.local);
        self.frozen = Some(Arc::new(elements));
    }
}

impl<T: PartialEq> PartialEq for LayeredVec<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

/// A table every fork shares whole. Reading goes straight to the table; writing through a handle
/// that is not the only one copies the table first, so only tables Pass 2 never writes use this.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Shared<T>(Arc<T>);

/// A shared map no fork writes.
pub(crate) type SharedMap<K, V> = Shared<HashMap<K, V>>;

impl<T> Shared<T> {
    /// A handle on the same table.
    pub(crate) fn fork(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> From<T> for Shared<T> {
    fn from(table: T) -> Self {
        Self(Arc::new(table))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        self.fork()
    }
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> std::ops::DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{LayeredMap, LayeredSet, LayeredVec, Shared};

    fn frozen_map() -> LayeredMap<u32, String> {
        let mut map = LayeredMap::default();
        map.insert(1, "one".to_string());
        map.insert(2, "two".to_string());
        map.freeze();
        map
    }

    #[test]
    fn a_fork_writes_only_its_own_layer() {
        let base = frozen_map();
        let mut fork = base.fork();
        assert_eq!(fork.insert(3, "three".to_string()), None);
        assert_eq!(fork.insert(1, "uno".to_string()), Some("one".to_string()));
        fork.get_mut(&2).unwrap().push('!');
        assert_eq!(fork.len(), 3);
        assert_eq!(fork.get(&1).map(String::as_str), Some("uno"));
        assert_eq!(fork.get(&2).map(String::as_str), Some("two!"));
        assert_eq!(fork.get(&3).map(String::as_str), Some("three"));
        assert_eq!(base.len(), 2);
        assert_eq!(base.get(&1).map(String::as_str), Some("one"));
        assert_eq!(base.get(&2).map(String::as_str), Some("two"));
        assert_eq!(base.get(&3), None);
    }

    #[test]
    fn a_fork_removes_and_restores_a_frozen_entry() {
        let base = frozen_map();
        let mut fork = base.fork();
        assert_eq!(fork.remove(&1), Some("one".to_string()));
        assert_eq!(fork.remove(&1), None);
        assert_eq!(fork.len(), 1);
        assert!(!fork.contains_key(&1));
        assert_eq!(fork.iter().count(), 1);
        assert_eq!(fork.insert(1, "again".to_string()), None);
        assert_eq!(fork.len(), 2);
        assert_eq!(fork.remove(&1), Some("again".to_string()));
        assert_eq!(fork.len(), 1);
        assert_eq!(base.get(&1).map(String::as_str), Some("one"));
    }

    #[test]
    fn iteration_yields_each_entry_once() {
        let mut fork = frozen_map().fork();
        fork.insert(2, "deux".to_string());
        fork.insert(3, "trois".to_string());
        let mut entries = fork
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect::<Vec<_>>();
        entries.sort_unstable();
        assert_eq!(entries, [(1, "one"), (2, "deux"), (3, "trois")]);
        let mut values = fork
            .values_mut()
            .map(|value| value.clone())
            .collect::<Vec<_>>();
        values.sort_unstable();
        assert_eq!(values, ["deux", "one", "trois"]);
    }

    #[test]
    fn freezing_a_fork_merges_its_layer() {
        let base = frozen_map();
        let mut fork = base.fork();
        fork.remove(&1);
        fork.insert(3, "three".to_string());
        fork.freeze();
        let again = fork.fork();
        assert_eq!(again.len(), 2);
        assert_eq!(again.get(&1), None);
        assert_eq!(again.get(&3).map(String::as_str), Some("three"));
        assert_eq!(again, fork);
        assert_ne!(again, base);
        assert_eq!(base.len(), 2);
    }

    #[test]
    fn a_set_fork_adds_members_locally() {
        let mut base = LayeredSet::default();
        assert!(base.insert(1));
        base.freeze();
        let mut fork = base.fork();
        assert!(!fork.insert(1));
        assert!(fork.insert(2));
        assert_eq!(fork.len(), 2);
        assert!(fork.contains(&2));
        assert!(!base.contains(&2));
    }

    #[test]
    fn a_vector_fork_appends_and_replaces_locally() {
        let mut base = LayeredVec::default();
        base.push(10);
        base.push(20);
        base.freeze();
        let mut fork = base.fork();
        fork.push(30);
        *fork.get_mut(0).unwrap() = 11;
        *fork.get_mut(2).unwrap() = 31;
        assert_eq!(fork.iter().copied().collect::<Vec<_>>(), [11, 20, 31]);
        assert_eq!(base.iter().copied().collect::<Vec<_>>(), [10, 20]);
        fork.freeze();
        assert_eq!(
            fork.fork().iter().copied().collect::<Vec<_>>(),
            [11, 20, 31]
        );
    }

    #[test]
    fn a_shared_table_is_copied_by_the_first_write_through_a_fork() {
        let mut base = Shared::<Vec<u32>>::default();
        base.push(1);
        let mut fork = base.fork();
        assert!(std::ptr::eq(&*base, &*fork));
        fork.push(2);
        assert_eq!(*base, [1]);
        assert_eq!(*fork, [1, 2]);
    }
}

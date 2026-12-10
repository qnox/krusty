//! The classifier's table of exact direct callable declarations, keyed by source name.
//!
//! Every reader goes through this type instead of a bare map, so the table's storage is one
//! decision of this module and a provider can change how a name's declarations are produced
//! without touching the readers.

use super::Callables;
use crate::fx_hash::HashMap;

#[derive(Clone, Default)]
pub struct DeclaredCallableTable {
    by_name: HashMap<String, Callables>,
}

impl DeclaredCallableTable {
    pub fn get(&self, name: &str) -> Option<&Callables> {
        self.by_name.get(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Callables> {
        self.by_name.get_mut(name)
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }

    pub fn remove(&mut self, name: &str) -> Option<Callables> {
        self.by_name.remove(name)
    }

    pub fn insert(&mut self, name: String, callables: Callables) -> Option<Callables> {
        self.by_name.insert(name, callables)
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.by_name.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &Callables> {
        self.by_name.values()
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Callables> {
        self.by_name.values_mut()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Callables)> {
        self.by_name.iter()
    }
}

impl std::ops::Index<&str> for DeclaredCallableTable {
    type Output = Callables;

    fn index(&self, name: &str) -> &Callables {
        &self.by_name[name]
    }
}

impl From<HashMap<String, Callables>> for DeclaredCallableTable {
    fn from(by_name: HashMap<String, Callables>) -> Self {
        Self { by_name }
    }
}

impl FromIterator<(String, Callables)> for DeclaredCallableTable {
    fn from_iter<I: IntoIterator<Item = (String, Callables)>>(iter: I) -> Self {
        Self {
            by_name: iter.into_iter().collect(),
        }
    }
}

impl IntoIterator for DeclaredCallableTable {
    type Item = (String, Callables);
    type IntoIter = std::collections::hash_map::IntoIter<String, Callables>;

    fn into_iter(self) -> Self::IntoIter {
        self.by_name.into_iter()
    }
}

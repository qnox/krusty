//! The properties a classifier declares, by name.
//!
//! Source can declare two properties of one name in a class; kotlinc reports both as a
//! redeclaration. The classifier keeps every declaration, in source order, each with its own
//! signature. A lookup by name selects the last declaration, which is the one a later declaration
//! has always shadowed, so selection stays what it was before duplicates were retained.

use std::collections::HashMap;
use std::ops::Index;

use super::DeclaredPropertySig;

#[derive(Clone, Debug, Default)]
pub struct DeclaredProperties {
    by_name: HashMap<String, Vec<DeclaredPropertySig>>,
}

impl DeclaredProperties {
    /// The declaration a lookup of `name` selects.
    pub fn get(&self, name: &str) -> Option<&DeclaredPropertySig> {
        self.by_name.get(name)?.last()
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut DeclaredPropertySig> {
        self.by_name.get_mut(name)?.last_mut()
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }

    /// Declare `property` as the selected declaration of `name`, replacing every earlier one.
    pub fn insert(&mut self, name: String, property: DeclaredPropertySig) {
        self.by_name.insert(name, vec![property]);
    }

    /// Declare `property` after the declarations of `name` already retained.
    pub fn declare(&mut self, name: String, property: DeclaredPropertySig) {
        self.by_name.entry(name).or_default().push(property);
    }

    /// The selected declaration of every name.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &DeclaredPropertySig)> {
        self.by_name
            .iter()
            .filter_map(|(name, declarations)| Some((name, declarations.last()?)))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut DeclaredPropertySig)> {
        self.by_name
            .iter_mut()
            .filter_map(|(name, declarations)| Some((name, declarations.last_mut()?)))
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.by_name.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &DeclaredPropertySig> {
        self.by_name
            .values()
            .filter_map(|declarations| declarations.last())
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut DeclaredPropertySig> {
        self.by_name
            .values_mut()
            .filter_map(|declarations| declarations.last_mut())
    }

    /// Every retained declaration, the shadowed ones included, grouped by name.
    pub fn every_declaration(&self) -> impl Iterator<Item = (&String, &DeclaredPropertySig)> {
        self.by_name
            .iter()
            .flat_map(|(name, declarations)| declarations.iter().map(move |d| (name, d)))
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

impl Index<&str> for DeclaredProperties {
    type Output = DeclaredPropertySig;

    fn index(&self, name: &str) -> &DeclaredPropertySig {
        self.get(name)
            .unwrap_or_else(|| panic!("no declared property `{name}`"))
    }
}

impl FromIterator<(String, DeclaredPropertySig)> for DeclaredProperties {
    fn from_iter<I: IntoIterator<Item = (String, DeclaredPropertySig)>>(iter: I) -> Self {
        let mut properties = Self::default();
        for (name, property) in iter {
            properties.declare(name, property);
        }
        properties
    }
}

impl Extend<(String, DeclaredPropertySig)> for DeclaredProperties {
    fn extend<I: IntoIterator<Item = (String, DeclaredPropertySig)>>(&mut self, iter: I) {
        for (name, property) in iter {
            self.insert(name, property);
        }
    }
}

impl<'a> IntoIterator for &'a DeclaredProperties {
    type Item = (&'a String, &'a DeclaredPropertySig);
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

impl<'a> IntoIterator for &'a mut DeclaredProperties {
    type Item = (&'a String, &'a mut DeclaredPropertySig);
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter_mut())
    }
}

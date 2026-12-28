//! A set that iterates in the order its members were first inserted.
//!
//! The identities a checked file references are opaque numbers a provider assigns when a
//! declaration is first touched, so ordering them by number would make the output depend on which
//! program touched a declaration first. The order the file's own IR names them in depends on that
//! file alone.

use std::collections::HashSet;
use std::hash::Hash;

#[derive(Clone, Debug)]
pub struct FirstSeenSet<T> {
    order: Vec<T>,
    members: HashSet<T>,
}

impl<T> Default for FirstSeenSet<T> {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            members: HashSet::new(),
        }
    }
}

impl<T: Copy + Eq + Hash> FirstSeenSet<T> {
    pub fn insert(&mut self, member: T) -> bool {
        let new = self.members.insert(member);
        if new {
            self.order.push(member);
        }
        new
    }

    pub fn contains(&self, member: &T) -> bool {
        self.members.contains(member)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.order.iter()
    }
}

impl<T: Copy + Eq + Hash> Extend<T> for FirstSeenSet<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, members: I) {
        for member in members {
            self.insert(member);
        }
    }
}

impl<T: Copy + Eq + Hash> FromIterator<T> for FirstSeenSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(members: I) -> Self {
        let mut set = Self::default();
        set.extend(members);
        set
    }
}

impl<T> IntoIterator for FirstSeenSet<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.order.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a FirstSeenSet<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.order.iter()
    }
}

/// Two sets are equal when they hold the same members, whatever order each saw them in.
impl<T: Eq + Hash> PartialEq for FirstSeenSet<T> {
    fn eq(&self, other: &Self) -> bool {
        self.members == other.members
    }
}

impl<T: Eq + Hash> Eq for FirstSeenSet<T> {}

#[cfg(test)]
mod tests {
    use super::FirstSeenSet;

    #[test]
    fn members_iterate_in_the_order_they_were_first_inserted() {
        let set: FirstSeenSet<u32> = [9, 3, 9, 7, 3].into_iter().collect();
        assert_eq!(set.len(), 3);
        assert_eq!(set.iter().copied().collect::<Vec<_>>(), vec![9, 3, 7]);
    }

    #[test]
    fn two_sets_with_the_same_members_are_equal_whatever_their_order() {
        let first: FirstSeenSet<u32> = [1, 2, 3].into_iter().collect();
        let second: FirstSeenSet<u32> = [3, 1, 2].into_iter().collect();
        assert_eq!(first, second);
        assert_ne!(first, [1, 2].into_iter().collect());
    }
}

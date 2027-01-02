//! A value many records hold at once: copying a handle is a reference count, and writing through a
//! handle that is not the only one copies the value first.
//!
//! Text and lists are `Shared<str>` and `Shared<[T]>`: one allocation to build, as the `String` or
//! `Vec` they replace costs, and none when empty.

use std::sync::Arc;

#[derive(PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shared<T: ?Sized>(Arc<T>);

impl<T: ?Sized> Default for Shared<T>
where
    Arc<T>: Default,
{
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T: ?Sized> Shared<T> {
    /// Another handle on the same value.
    pub fn fork(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Clone> Shared<T> {
    /// The value itself, copied only while another handle still holds it.
    pub fn into_owned(self) -> T {
        Arc::unwrap_or_clone(self.0)
    }
}

impl<T> Shared<[T]> {
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    /// Changes the list's length or order. The list is rebuilt, so no other handle sees it.
    pub fn edit(&mut self, change: impl FnOnce(&mut Vec<T>))
    where
        T: Clone,
    {
        let mut values = self.0.to_vec();
        change(&mut values);
        *self = Self::from(values);
    }

    /// The elements as a list of their own.
    pub fn owned(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.0.to_vec()
    }

    /// The elements as a boxed list of their own.
    pub fn boxed(&self) -> Box<[T]>
    where
        T: Clone,
    {
        self.0.to_vec().into_boxed_slice()
    }

    /// The list with the element at `position` left out.
    pub fn without(&self, position: usize) -> Self
    where
        T: Clone,
    {
        let mut values = self.0.to_vec();
        values.remove(position);
        Self::from(values)
    }
}

impl Shared<str> {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self(Arc::new(value))
    }
}

impl<T> From<Vec<T>> for Shared<[T]> {
    fn from(values: Vec<T>) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        Self(Arc::from(values))
    }
}

impl<T: Clone> From<&[T]> for Shared<[T]> {
    fn from(values: &[T]) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        Self(Arc::from(values))
    }
}

impl From<&str> for Shared<str> {
    fn from(text: &str) -> Self {
        if text.is_empty() {
            return Self::default();
        }
        Self(Arc::from(text))
    }
}

impl From<String> for Shared<str> {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl From<&String> for Shared<str> {
    fn from(text: &String) -> Self {
        Self::from(text.as_str())
    }
}

impl<A> FromIterator<A> for Shared<[A]> {
    fn from_iter<I: IntoIterator<Item = A>>(items: I) -> Self {
        Self::from(items.into_iter().collect::<Vec<_>>())
    }
}

impl<T: ?Sized> Clone for Shared<T> {
    fn clone(&self) -> Self {
        self.fork()
    }
}

impl<T: std::fmt::Debug + ?Sized> std::fmt::Debug for Shared<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T: std::fmt::Display + ?Sized> std::fmt::Display for Shared<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T: ?Sized> std::ops::Deref for Shared<T> {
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

impl<T: Clone> std::ops::DerefMut for Shared<[T]> {
    fn deref_mut(&mut self) -> &mut [T] {
        Arc::make_mut(&mut self.0)
    }
}

impl<'a, T: ?Sized> IntoIterator for &'a Shared<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&*self.0).into_iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut Shared<[T]> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).iter_mut()
    }
}

impl PartialEq<str> for Shared<str> {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for Shared<str> {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl PartialEq<String> for Shared<str> {
    fn eq(&self, other: &String) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<Shared<str>> for String {
    fn eq(&self, other: &Shared<str>) -> bool {
        self == &*other.0
    }
}

impl PartialEq<Shared<str>> for str {
    fn eq(&self, other: &Shared<str>) -> bool {
        self == &*other.0
    }
}

impl PartialEq<Shared<str>> for &str {
    fn eq(&self, other: &Shared<str>) -> bool {
        *self == &*other.0
    }
}

impl<T: PartialEq> PartialEq<Vec<T>> for Shared<[T]> {
    fn eq(&self, other: &Vec<T>) -> bool {
        *self.0 == **other
    }
}

impl<T: PartialEq> PartialEq<Shared<[T]>> for Vec<T> {
    fn eq(&self, other: &Shared<[T]>) -> bool {
        **self == *other.0
    }
}

impl<T: PartialEq<U>, U, const N: usize> PartialEq<[U; N]> for Shared<[T]> {
    fn eq(&self, other: &[U; N]) -> bool {
        *self.0 == *other
    }
}

impl<T: PartialEq> PartialEq<&[T]> for Shared<[T]> {
    fn eq(&self, other: &&[T]) -> bool {
        *self.0 == **other
    }
}

#[cfg(test)]
mod tests {
    use super::Shared;

    #[test]
    fn copies_hold_one_value_until_one_is_written() {
        let original = Shared::<[u32]>::from(vec![1, 2]);
        let mut copy = original.clone();
        assert!(std::ptr::eq(original.as_ptr(), copy.as_ptr()));
        copy[0] = 3;
        assert_eq!(original, [1, 2]);
        assert_eq!(copy, [3, 2]);
        copy.edit(|values| values.push(4));
        assert_eq!(original, [1, 2]);
        assert_eq!(copy, [3, 2, 4]);
        assert_eq!(copy.without(1), [3, 4]);
        assert_eq!(copy, [3, 2, 4]);
    }
}

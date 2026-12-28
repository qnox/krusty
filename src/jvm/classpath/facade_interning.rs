//! Interning a multifile facade once for all the functions that name it.

use crate::fx_hash::HashMap;
use crate::jvm::classpath::{NameId, NameTree};
use crate::types::TypeName;

/// The facade a class's metadata names for its non-public statics, interned for the first of them.
pub(super) struct ClassFacade<'a, T> {
    spelling: Option<&'a str>,
    interned: Option<T>,
}

impl<'a, T: Copy> ClassFacade<'a, T> {
    pub(super) fn named(spelling: Option<&'a str>) -> Self {
        ClassFacade {
            spelling,
            interned: None,
        }
    }

    /// The facade of one static of the class: none for a public static, whose owner is the facade
    /// already, and none in a class that names no facade.
    pub(super) fn of_static(&mut self, public: bool, intern: impl FnOnce(&str) -> T) -> Option<T> {
        if public {
            return None;
        }
        let spelling = self.spelling?;
        Some(*self.interned.get_or_insert_with(|| intern(spelling)))
    }
}

/// The facades of one package index's candidates, each copied into the index's names once.
#[derive(Default)]
pub(super) struct IndexedFacades(HashMap<TypeName, NameId>);

impl IndexedFacades {
    pub(super) fn id(&mut self, names: &NameTree, facade: TypeName) -> NameId {
        *self
            .0
            .entry(facade)
            .or_insert_with(|| crate::types::insert_type_name_in(names, facade))
    }
}

#[cfg(test)]
mod tests {
    use super::{ClassFacade, IndexedFacades};
    use crate::jvm::classpath::NameTree;
    use crate::types::type_name;

    #[test]
    fn a_class_interns_its_facade_for_its_first_non_public_static_only() {
        let mut interned = 0;
        let mut facade = ClassFacade::named(Some("demo/FacadeKt"));
        let mut of_static = |public| {
            facade.of_static(public, |spelling| {
                interned += 1;
                spelling.len()
            })
        };
        assert_eq!(of_static(true), None);
        assert_eq!(of_static(false), Some(13));
        assert_eq!(of_static(false), Some(13));
        assert_eq!(interned, 1);
    }

    #[test]
    fn a_class_that_names_no_facade_has_none() {
        let mut facade = ClassFacade::<usize>::named(None);
        assert_eq!(facade.of_static(false, str::len), None);
    }

    #[test]
    fn an_index_gives_one_facade_one_id() {
        let names = NameTree::default();
        let mut facades = IndexedFacades::default();
        let first = facades.id(&names, type_name("demo/FacadeKt"));
        let other = facades.id(&names, type_name("demo/OtherKt"));
        assert_eq!(facades.id(&names, type_name("demo/FacadeKt")), first);
        assert_ne!(first, other);
    }
}

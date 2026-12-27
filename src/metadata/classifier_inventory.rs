//! Declaration ownership and order of the nested classifiers listed in Class metadata.

use crate::fx_hash::HashMap;
use crate::ir::{IrClass, IrFile};
use crate::types::{ClassifierDeclarationName, TypeName};

/// The file's named source children by direct owner, using the class identities of this IR snapshot.
pub struct NestedClassifierInventory<'ir> {
    children: HashMap<TypeName, Vec<(Option<u32>, &'ir str)>>,
}

impl<'ir> NestedClassifierInventory<'ir> {
    pub fn new(ir: &'ir IrFile) -> Self {
        let local_owners = super::local_classifiers::potential_local_owners(ir);
        let mut children: HashMap<_, Vec<_>> = HashMap::default();
        for (index, child) in ir.classes.iter().enumerate() {
            // An entry's body is the entry's class, not a classifier its enum declares.
            if !child.is_source_declared
                || child.is_compiler_generated
                || child.enclosure.is_some()
                || child.is_enum_entry
            {
                continue;
            }
            let local = local_owners.as_ref().is_some_and(|owners| {
                super::local_classifiers::is_local_in(ir, child, &|owner| {
                    owners.get(&owner).copied()
                })
            });
            let (owner, segment) = if local {
                let Some(owner) = child.fq_name.nested_owner() else {
                    continue;
                };
                let segment = child
                    .fq_name
                    .nested_segment_within(owner)
                    .expect("a recorded local child belongs to its exact owner");
                (owner, segment)
            } else {
                let Some(ClassifierDeclarationName::Nested { owner, name }) =
                    &child.declaration_name
                else {
                    continue;
                };
                (*owner, name.as_ref())
            };
            let order = ir.class_source_order(index as crate::ir::ClassId);
            children.entry(owner).or_default().push((order, segment));
        }
        for group in children.values_mut() {
            group.sort_by_key(|&(order, _)| order);
        }
        Self { children }
    }

    /// Direct declared children in source order, then published generated names and the companion.
    pub fn names<'a>(&'a self, class: &'a IrClass) -> Vec<&'a str> {
        let mut names = self
            .children
            .get(&class.fq_name)
            .into_iter()
            .flatten()
            .map(|&(order, name)| {
                order.expect("a source classifier carries its stable declaration order");
                name
            })
            .collect::<Vec<_>>();
        names.extend(
            class
                .published_nested_classifiers
                .iter()
                .map(String::as_str),
        );
        if let Some(companion) = class.companion_class {
            let segment = companion
                .nested_segment_within(class.fq_name)
                .expect("a declared companion belongs to its exact owner");
            if !names.contains(&segment) {
                names.push(segment);
            }
        }
        names
    }

    /// The source order of each [`Self::names`] entry, in the same order: `None` for a name a
    /// plugin published or a companion no source declaration spells.
    pub fn source_orders(&self, class: &IrClass) -> Vec<Option<u32>> {
        let mut orders = self
            .children
            .get(&class.fq_name)
            .into_iter()
            .flatten()
            .map(|&(order, _)| order)
            .collect::<Vec<_>>();
        orders.resize(self.names(class).len(), None);
        orders
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    fn declared_child(
        ir: &mut IrFile,
        realized: TypeName,
        owner: TypeName,
        name: &str,
        order: u32,
        local: bool,
    ) {
        let mut class = IrClass::synthetic(realized);
        class.is_source_declared = true;
        class.is_compiler_generated = false;
        class.is_local_class = local;
        class.declaration_name = Some(ClassifierDeclarationName::Nested {
            owner,
            name: name.into(),
        });
        let id = ir.add_class(class);
        ir.record_class_source_order(id, order);
    }

    #[test]
    fn nested_metadata_uses_source_order_and_the_realized_names_of_locals() {
        let owner = type_name("sample/Owner");
        let lexical_owner = type_name("sample/Original");
        let mut parent = IrClass::synthetic(owner);
        parent.companion_class = Some(owner.nested_child("Companion"));
        parent.published_nested_classifiers = vec!["Second".into(), "Companion".into()];
        let mut ir = IrFile::default();
        let id = ir.add_class(parent);
        declared_child(
            &mut ir,
            owner.nested_child("Second"),
            owner,
            "Second",
            10,
            false,
        );
        declared_child(
            &mut ir,
            owner.nested_child("Third"),
            owner,
            "Third",
            10,
            false,
        );
        declared_child(
            &mut ir,
            owner.nested_child("Renamed"),
            lexical_owner,
            "Original",
            3,
            true,
        );

        assert_eq!(
            NestedClassifierInventory::new(&ir).names(&ir.classes[id as usize]),
            ["Renamed", "Second", "Third", "Second", "Companion"],
        );
    }
}

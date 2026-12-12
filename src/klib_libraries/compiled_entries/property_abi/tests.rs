use super::*;
use crate::klib::KlibArchive;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::{read_declaration_trees, KlibIrModuleTrees};
use crate::types::type_name;

#[test]
fn a_proven_transformed_getter_rejects_disagreement_with_its_backing_field() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_compiled_property/compiledProperty.klib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path.clone())]).unwrap();
    let class = libraries
        .inventory
        .classifier(type_name("fixture/compiledproperty/Slots"))
        .unwrap();
    let [property] = class.properties.as_slice() else {
        panic!("one declared property");
    };
    let mut trees = read_declaration_trees(&KlibArchive::open(&path).unwrap())
        .unwrap()
        .into_trees();
    let (tree, owner) = trees
        .iter_mut()
        .find_map(|tree| {
            let KlibIrMember::Class(id) = tree.declaration else {
                return None;
            };
            let owner = tree.arena.class(id).clone();
            (owner.base.symbol.signature == KlibIrSignature::Public(class.signature.clone()))
                .then_some((tree, owner))
        })
        .expect("the exact serialized property owner");
    let mut owner = owner;
    let mut matching = owner
        .members
        .iter_mut()
        .filter_map(|member| match member {
            KlibIrMember::Property(slot)
                if slot.base.symbol.signature
                    == KlibIrSignature::Public(property.signature.clone()) =>
            {
                Some(slot)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [slot] = matching.as_mut_slice() else {
        panic!("one exact serialized property slot");
    };
    let unit = tree.arena.function(slot.setter.unwrap()).return_type;
    slot.backing_field.as_mut().unwrap().ty = unit;
    tree.declaration = KlibIrMember::Class(tree.arena.push_class(owner));

    let compiled = CompiledEntries::of(Arc::new(KlibIrModuleTrees::from_trees(trees).unwrap()));
    assert_eq!(
        compiled
            .pair_property(
                &property.declaration,
                &property.getter,
                property.setter.as_ref()
            )
            .err(),
        Some("the transformed property backing field has a different type from its getter result")
    );
}

use super::*;
use crate::klib::KlibArchive;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::metadata::id_signature::{
    package_property_accessor_signature, MetadataAccessor, MetadataClass,
};
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::{read_declaration_trees, KlibIrModuleTrees};
use crate::types::type_name;

#[test]
fn transformed_property_accessors_require_the_producers_identity_and_field_type() {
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
    let container = MetadataContainer {
        package: class.signature.package().segments(),
        classes: &[MetadataClass {
            name: "Slots",
            type_params: &[],
            expect: false,
        }],
        native_interop_library: false,
    };
    let source_setter = package_property_accessor_signature(
        container,
        &property.declaration,
        MetadataAccessor::Setter,
    )
    .unwrap();
    assert_eq!(source_setter.member_id(), 0x1be65498f65ba463);
    assert_eq!(
        property.setter.as_ref().unwrap().member_id(),
        0xfd1effd0aedb1631
    );
    for (wrong_setter, expected) in [
        (
            false,
            "the transformed property backing field has a different type from its getter result",
        ),
        (
            true,
            "the transformed property setter disagrees with its compiled identity",
        ),
    ] {
        let mut trees = read_declaration_trees(&KlibArchive::open(&path).unwrap())
            .unwrap()
            .into_trees();
        let (tree, mut owner) = trees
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
        let setter = slot.setter.unwrap();
        if wrong_setter {
            tree.arena.function_mut(setter).base.symbol.signature =
                KlibIrSignature::Accessor(source_setter.clone());
        } else {
            slot.backing_field.as_mut().unwrap().ty = tree.arena.function(setter).return_type;
        }
        tree.declaration = KlibIrMember::Class(tree.arena.push_class(owner));

        let compiled = CompiledEntries::of(Arc::new(KlibIrModuleTrees::from_trees(trees).unwrap()));
        assert_eq!(
            compiled
                .pair_property(container, &property.declaration, &property.getter)
                .err(),
            Some(expected)
        );
    }
}

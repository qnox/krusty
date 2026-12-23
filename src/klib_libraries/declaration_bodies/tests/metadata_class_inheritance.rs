use super::*;
use crate::libraries::KlibDependencyCallable;
use crate::metadata::id_signature::KlibAccessorIdSignature;
use crate::metadata::klib_ir::tree::KlibIrProperty;

const INTEROP: u64 = 0b100;

fn rendered(line: &str) -> KlibPublicIdSignature {
    KlibPublicIdSignature::from_rendered(line).expect("a rendered signature")
}

fn getter(property: KlibPublicIdSignature, mask: u64) -> KlibAccessorIdSignature {
    let id = 7_179_665_485_603_104_315;
    KlibAccessorIdSignature::new(property, "<get-rawPtr>".into(), id, mask)
}

/// A module serializing the class `fixture/Base` with its `rawPtr` property and getter.
fn base_module() -> KlibIrDeclarationTree {
    declaring_module("Base")
}

/// A module serializing the class `fixture/<name>` with its `rawPtr` property and getter.
fn declaring_module(name: &str) -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let owner = class_symbol("fixture", name);
    let mut constructor = empty_constructor(
        &mut arena,
        owner.clone(),
        constructor_symbol("kotlin", "Any"),
    );
    constructor.base.symbol = constructor_symbol("fixture", name);
    let mut accessor = constructor.clone();
    let constructor = arena.push_function(constructor);
    accessor.constructor = false;
    accessor.base.symbol = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Accessor(getter(
            rendered(&format!("fixture/{name}.rawPtr|rawPtr{{}}[0]")),
            0,
        )),
    };
    let accessor = arena.push_function(accessor);
    let property = KlibIrMember::Property(KlibIrProperty {
        base: KlibIrDeclarationBase {
            symbol: KlibIrSymbol {
                kind: KlibIrSymbolKind::Property,
                signature: KlibIrSignature::Public(rendered(&format!(
                    "fixture/{name}.rawPtr|rawPtr{{}}[0]"
                ))),
            },
            origin: "DEFINED".into(),
            flags: 0,
            annotations: Vec::new(),
        },
        name: "rawPtr".into(),
        backing_field: None,
        getter: Some(accessor),
        setter: None,
    });
    let class = arena.push_class(KlibIrClass {
        base: KlibIrDeclarationBase {
            symbol: owner,
            origin: "DEFINED".to_owned(),
            flags: 0,
            annotations: Vec::new(),
        },
        name: name.into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members: vec![KlibIrMember::Function(constructor), property],
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    }
}

/// `consumer` depends on `interop`, which declares the struct class `interop/Struct` in its
/// metadata alone, and on `stdlib`, which serializes `fixture/Base`.
fn bodies(
    struct_supertypes: Vec<KlibPublicIdSignature>,
    consumer_depends_on_interop: bool,
) -> KlibDeclarationBodies {
    let dependencies = if consumer_depends_on_interop {
        vec!["interop".to_owned(), "stdlib".to_owned()]
    } else {
        vec!["stdlib".to_owned()]
    };
    KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new(
            "consumer".to_owned(),
            dependencies,
            KlibIrModuleTrees::default(),
        ),
        KlibBodyLibrary::new(
            "interop".to_owned(),
            ["stdlib".to_owned()],
            KlibIrModuleTrees::default(),
        )
        .declaring_metadata_classes([(rendered("interop/Struct|null[100]"), struct_supertypes)]),
        KlibBodyLibrary::new(
            "stdlib".to_owned(),
            Vec::<String>::new(),
            KlibIrModuleTrees::from_trees(vec![base_module(), declaring_module("Other")]).unwrap(),
        ),
    ])
    .expect("the fixture has unique modules")
}

fn inherited_getter() -> KlibDeclarationSignature {
    KlibDeclarationSignature::Accessor(getter(
        rendered("interop/Struct.rawPtr|rawPtr{}[100]"),
        INTEROP,
    ))
}

#[test]
fn an_accessor_a_metadata_only_class_inherits_links_to_its_supertype_declaration() {
    let bodies = bodies(vec![rendered("fixture/Base|null[0]")], true);
    let expected = KlibDependencyCallable {
        module: "stdlib".to_owned(),
        declaration: KlibDeclarationSignature::Accessor(getter(
            rendered("fixture/Base.rawPtr|rawPtr{}[0]"),
            0,
        )),
    };
    assert!(matches!(
        bodies.linked_origin("consumer", &inherited_getter()),
        KlibCalleeOrigin::Exact(origin) if origin == expected
    ));
}

#[test]
fn a_metadata_only_class_without_the_supertype_declaring_the_member_inherits_nothing() {
    let bodies = bodies(Vec::new(), true);
    assert!(matches!(
        bodies.linked_origin("consumer", &inherited_getter()),
        KlibCalleeOrigin::Missing
    ));
}

#[test]
fn a_body_whose_producer_graph_omits_the_declaring_library_inherits_nothing() {
    let bodies = bodies(vec![rendered("fixture/Base|null[0]")], false);
    assert!(matches!(
        bodies.linked_origin("consumer", &inherited_getter()),
        KlibCalleeOrigin::Missing
    ));
}

#[test]
fn a_member_a_class_inherits_from_two_supertypes_stands_for_the_declaration_of_each() {
    let bodies = bodies(
        vec![
            rendered("fixture/Base|null[0]"),
            rendered("fixture/Other|null[0]"),
        ],
        true,
    );
    let declared = |name: &str| KlibDependencyCallable {
        module: "stdlib".to_owned(),
        declaration: KlibDeclarationSignature::Accessor(getter(
            rendered(&format!("fixture/{name}.rawPtr|rawPtr{{}}[0]")),
            0,
        )),
    };
    assert_eq!(
        bodies.inherited_declarations("consumer", &inherited_getter(), &[]),
        Ok(vec![declared("Base"), declared("Other")])
    );
}

#[test]
fn a_member_one_supertype_declares_stands_for_that_declaration_alone() {
    let bodies = bodies(vec![rendered("fixture/Base|null[0]")], true);
    let declared = KlibDependencyCallable {
        module: "stdlib".to_owned(),
        declaration: KlibDeclarationSignature::Accessor(getter(
            rendered("fixture/Base.rawPtr|rawPtr{}[0]"),
            0,
        )),
    };
    assert_eq!(
        bodies.inherited_declarations("consumer", &inherited_getter(), &[]),
        Ok(vec![declared])
    );
}

#[test]
fn a_member_stands_for_the_declaration_each_other_supertype_of_the_class_declares() {
    let bodies = bodies(Vec::new(), true);
    let base =
        KlibDeclarationSignature::Accessor(getter(rendered("fixture/Base.rawPtr|rawPtr{}[0]"), 0));
    let declared = |name: &str| KlibDependencyCallable {
        module: "stdlib".to_owned(),
        declaration: KlibDeclarationSignature::Accessor(getter(
            rendered(&format!("fixture/{name}.rawPtr|rawPtr{{}}[0]")),
            0,
        )),
    };
    assert_eq!(
        bodies.inherited_declarations("consumer", &base, &[rendered("fixture/Other|null[0]")]),
        Ok(vec![declared("Base"), declared("Other")])
    );
    assert_eq!(
        bodies.inherited_declarations("consumer", &base, &[]),
        Ok(vec![declared("Base")])
    );
}

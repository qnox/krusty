use super::*;

fn owner_tree() -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let owner = class_symbol("fixture", "Owner");
    let mut constructor = empty_constructor(
        &mut arena,
        owner.clone(),
        constructor_symbol("kotlin", "Any"),
    );
    constructor.base.symbol = constructor_symbol("fixture", "Owner");
    let constructor = arena.push_function(constructor);
    let class = arena.push_class(KlibIrClass {
        base: KlibIrDeclarationBase {
            symbol: owner,
            origin: "DEFINED".to_owned(),
            flags: 0,
            annotations: Vec::new(),
        },
        name: "Owner".into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members: vec![KlibIrMember::Function(constructor)],
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    }
}

fn public_owner<'a>(bodies: &'a KlibDeclarationBodies, module: &str) -> KlibClassMember<'a> {
    let KlibIrSignature::Public(signature) = class_symbol("fixture", "Owner").signature else {
        unreachable!();
    };
    let identity = KlibDependencyCallable {
        module: module.to_owned(),
        declaration: declaration_signature(&constructor_symbol("fixture", "Owner").signature)
            .unwrap(),
    };
    bodies
        .class_member_header(&identity, &signature, None)
        .expect("unambiguous header")
        .expect("direct constructor")
}

#[test]
fn repeated_raw_constructor_members_decline_as_non_unique() {
    let mut tree = owner_tree();
    let KlibIrMember::Class(class) = tree.declaration else {
        panic!("the tree declares the class");
    };
    let header = tree.arena.class_mut(class);
    let KlibIrSignature::Public(signature) = header.base.symbol.signature.clone() else {
        panic!("the class has a public identity");
    };
    let [KlibIrMember::Function(constructor)] = header.members.as_slice() else {
        panic!("the class declares one constructor");
    };
    let constructor = *constructor;
    header.members.push(KlibIrMember::Function(constructor));
    let identity = KlibDependencyCallable {
        module: "producer".into(),
        declaration: declaration_signature(&tree.arena.function(constructor).base.symbol.signature)
            .expect("public constructor identity"),
    };
    let trees =
        KlibIrModuleTrees::from_trees(vec![tree]).expect("one indexed function declaration");
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new(identity.module.clone(), [], trees),
        KlibBodyLibrary::new(
            "other".into(),
            [],
            KlibIrModuleTrees::from_trees(vec![owner_tree()]).unwrap(),
        ),
    ])
    .expect("two producers with the same serialized identities");

    let unique = public_owner(&bodies, "other");
    assert!(unique.function.constructor);
    for _ in 0..2 {
        assert_eq!(
            bodies
                .class_member_header(&identity, &signature, None)
                .err(),
            Some("the serialized callable is not a unique direct class member")
        );
        assert!(std::ptr::eq(
            unique.function,
            public_owner(&bodies, "other").function
        ));
    }
}

#[test]
fn direct_accessor_slots_track_role_and_property_group() {
    use crate::libraries::KlibAccessorRole::{Getter, Setter};
    use crate::metadata::id_signature::KlibAccessorIdSignature;
    use crate::metadata::klib_ir::tree::KlibIrProperty;

    let mut tree = owner_tree();
    let KlibIrMember::Class(class) = tree.declaration else {
        panic!("one serialized class");
    };
    let KlibIrSignature::Public(owner) = tree.arena.class(class).base.symbol.signature.clone()
    else {
        panic!("public owner");
    };
    let KlibIrSignature::Public(group) = class_symbol("fixture", "Owner.value").signature else {
        panic!("public property signature");
    };
    let accessor = KlibAccessorIdSignature::new(group.clone(), "<get-value>".into(), 17, 0);
    let KlibIrMember::Function(function) = tree.arena.class(class).members[0] else {
        panic!("one serialized function");
    };
    let mut getter = tree.arena.function(function).clone();
    getter.constructor = false;
    getter.base.symbol = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Accessor(accessor.clone()),
    };
    let getter = tree.arena.push_function(getter);
    let property = |signature| {
        KlibIrMember::Property(KlibIrProperty {
            base: KlibIrDeclarationBase {
                symbol: KlibIrSymbol {
                    kind: KlibIrSymbolKind::Property,
                    signature,
                },
                origin: "DEFINED".into(),
                flags: 0,
                annotations: Vec::new(),
            },
            name: "value".into(),
            backing_field: None,
            getter: Some(getter),
            setter: Some(getter),
        })
    };
    tree.arena.class_mut(class).members.extend([
        property(KlibIrSignature::Public(group.clone())),
        property(class_symbol("fixture", "Owner.other").signature),
    ]);
    let identity = KlibDependencyCallable {
        module: "producer".into(),
        declaration: KlibDeclarationSignature::Accessor(accessor),
    };
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![KlibBodyLibrary::new(
        identity.module.clone(),
        [],
        KlibIrModuleTrees::from_trees(vec![tree]).unwrap(),
    )])
    .unwrap();
    let lookup = |role| bodies.class_member_header(&identity, &owner, role);
    let explicit = lookup(Some(Getter)).unwrap().unwrap().function;
    let inferred = lookup(None).unwrap().unwrap().function;
    assert!(std::ptr::eq(explicit, inferred));
    assert_eq!(
        lookup(Some(Setter)).err(),
        Some("the serialized callable is not a unique direct class member")
    );
    let absent = KlibDependencyCallable {
        module: identity.module.clone(),
        declaration: KlibDeclarationSignature::Accessor(KlibAccessorIdSignature::new(
            group,
            "<get-value>".into(),
            18,
            0,
        )),
    };
    assert_eq!(
        bodies
            .class_member_header(&absent, &owner, Some(Getter))
            .err(),
        Some("the serialized callable is not a unique direct class member")
    );
}

use super::*;
use crate::metadata::klib_ir::tree::KlibIrParameter;

const PRIVATE: u64 = 1 << 1;
const PUBLIC: u64 = 3 << 1;
const INTERFACE: u64 = 1 << 6;

fn member_symbol(owner: &str, name: &str) -> KlibIrSymbol {
    let package = ["fixture".to_owned()];
    let classes = [ClassScope::<KotlinType> {
        name: owner,
        type_parameters: Vec::new(),
        expect: false,
    }];
    let signature = callable_signature(
        DeclarationContainer {
            package: &package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name,
            contexts: Vec::new(),
            receiver: None,
            params: Vec::new(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .expect("an empty member is signable");
    KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Public(signature),
    }
}

fn declaration_base(symbol: KlibIrSymbol, flags: u64) -> KlibIrDeclarationBase {
    KlibIrDeclarationBase {
        symbol,
        origin: "DEFINED".to_owned(),
        flags,
        annotations: Vec::new(),
    }
}

/// An interface `I` declaring the bodied members `hidden` (private) and `shown` (public), and a
/// class `C` that implements it and declares nothing, both serialized by one module.
fn interface_and_implementor() -> KlibDeclarationBodies {
    interface_and_implementor_declaring(&[
        ("hidden", PRIVATE, true, &[]),
        ("shown", PUBLIC, true, &[]),
    ])
}

/// The interface `I` and its implementor `C` with `I` declaring `members`: a name, its flags,
/// whether it has a body, and the members of `I` it overrides.
fn interface_and_implementor_declaring(
    members: &[(&str, u64, bool, &[&str])],
) -> KlibDeclarationBodies {
    let interface_symbol = class_symbol("fixture", "I");
    let mut arena = KlibIrArena::default();
    let ty = arena.push_type(KlibIrType::Error {
        annotations: Vec::new(),
    });
    let receiver = KlibIrParameter {
        base: declaration_base(
            KlibIrSymbol {
                kind: KlibIrSymbolKind::ValueParameter,
                signature: KlibIrSignature::FileLocal { file: 0, slot: 0 },
            },
            0,
        ),
        name: "<this>".to_owned(),
        ty,
        vararg_element_type: None,
        default_value: None,
    };
    let mut member = |name: &str, flags: u64, body: bool, overridden: &[&str]| {
        let mut function = empty_constructor(
            &mut arena,
            interface_symbol.clone(),
            constructor_symbol("kotlin", "Any"),
        );
        function.base = declaration_base(member_symbol("I", name), flags);
        function.name = name.to_owned();
        function.constructor = false;
        function.dispatch_receiver = Some(receiver.clone());
        function.body = body.then(|| KlibIrBody::Block(Vec::new()));
        function.overridden = overridden
            .iter()
            .map(|name| member_symbol("I", name))
            .collect();
        KlibIrMember::Function(arena.push_function(function))
    };
    let members = members
        .iter()
        .map(|&(name, flags, body, overridden)| member(name, flags, body, overridden))
        .collect::<Vec<_>>();
    let interface = arena.push_class(KlibIrClass {
        base: declaration_base(interface_symbol.clone(), INTERFACE),
        name: "I".into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members,
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    let interface_tree = KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(interface),
    };

    let mut arena = KlibIrArena::default();
    let supertype = arena.push_type(KlibIrType::Simple {
        classifier: interface_symbol,
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    let implementor = arena.push_class(KlibIrClass {
        base: declaration_base(class_symbol("fixture", "C"), 0),
        name: "C".into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: vec![supertype],
        members: Vec::new(),
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    let implementor_tree = KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(implementor),
    };
    KlibDeclarationBodies::from_body_libraries(vec![KlibBodyLibrary::new(
        "producer".to_owned(),
        [],
        KlibIrModuleTrees::from_trees(vec![interface_tree, implementor_tree])
            .expect("two indexed class declarations"),
    )])
    .expect("one producer")
}

fn identity(name: &str) -> KlibDependencyCallable {
    KlibDependencyCallable {
        module: "producer".to_owned(),
        declaration: declaration_signature(&member_symbol("I", name).signature)
            .expect("a public member identity"),
    }
}

#[test]
fn a_class_inherits_the_implementations_of_its_interfaces_public_members_only() {
    let bodies = interface_and_implementor();
    let implementor = class_symbol("fixture", "C").signature;
    assert_eq!(
        bodies.inherited_implementations_of("producer", &implementor),
        Ok(vec![(identity("shown"), vec![identity("shown")])]),
        "the interface's private member is no declaration the class implements"
    );
}

#[test]
fn an_interface_default_that_overrides_another_declaration_also_implements_itself() {
    let bodies = interface_and_implementor_declaring(&[
        ("base", PUBLIC, false, &[]),
        ("derived", PUBLIC, true, &["base"]),
    ]);
    let implementor = class_symbol("fixture", "C").signature;
    assert_eq!(
        bodies.inherited_implementations_of("producer", &implementor),
        Ok(vec![(
            identity("derived"),
            vec![identity("base"), identity("derived")]
        )]),
        "the default is reached through its own interface slot as well as the one it overrides"
    );
}

mod language_function_overrides;

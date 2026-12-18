//! Classes and override edges a library's serialized IR declares that its metadata does not.

use super::*;
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, Placement,
};
use crate::metadata::semantic::KotlinType;

/// A library's serialized declaration of a non-generic class carries the facts its provider
/// records, so a class only the serialized IR declares is read as one.
#[test]
fn a_serialized_class_contract_is_the_one_its_provider_records() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    for class in [
        "kotlin/coroutines/EmptyCoroutineContext",
        "kotlin/time/DurationUnit",
        "kotlin/Unit",
    ] {
        let recorded = libraries
            .klib_body_class_contract(type_name(class))
            .expect("a recorded class contract");
        let serialized = crate::klib_lowering::serialized_class_contract(
            libraries.declaration_bodies(),
            &recorded.module,
            &recorded.signature,
            recorded.classifier,
        )
        .expect("a serialized class contract");
        assert_eq!(serialized, recorded, "{class}");
    }
}

/// An ordinary class serializes no primary constructor, so its serialized declaration is not a
/// contract: the one a provider records carries the primary that the serialized one cannot.
#[test]
fn an_ordinary_serialized_class_has_no_contract() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let recorded = libraries
        .klib_body_class_contract(type_name("kotlin/NotImplementedError"))
        .expect("a recorded class contract");
    assert_eq!(recorded.kind, crate::libraries::TypeKind::Class);
    assert_eq!(
        crate::klib_lowering::serialized_class_contract(
            libraries.declaration_bodies(),
            &recorded.module,
            &recorded.signature,
            recorded.classifier,
        ),
        None
    );
}

/// A generic class has formals the serialized declaration alone does not bind.
#[test]
fn a_generic_serialized_class_has_no_contract() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let recorded = libraries
        .klib_body_class_contract(type_name("kotlin/Result"))
        .expect("a recorded class contract");
    assert_eq!(
        crate::klib_lowering::serialized_class_contract(
            libraries.declaration_bodies(),
            &recorded.module,
            &recorded.signature,
            recorded.classifier,
        ),
        None
    );
}

/// `Continuation0.invoke` overrides `Function0.invoke`, which the compiler declares and no
/// library serializes, so the edge names no declaration to carry.
#[test]
fn an_override_of_a_builtin_function_member_names_no_serialized_declaration() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let bodies = libraries.declaration_bodies();
    let package = ["kotlin".to_owned()];
    let classes = [ClassScope::<KotlinType> {
        name: "Function0",
        type_parameters: Vec::new(),
        expect: false,
    }];
    let invoke = callable_signature(
        DeclarationContainer {
            package: &package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name: "invoke",
            contexts: Vec::new(),
            receiver: None,
            params: Vec::new(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .expect("the builtin member's signature");
    assert_eq!(
        bodies.overridden_declarations("stdlib", &KlibDeclarationSignature::Public(invoke)),
        Ok(Vec::new())
    );
}

/// A class the library's metadata declares keeps the provider as its one source of contract, even
/// when the serialized IR also declares it; only a class a compiler plugin added to the library's
/// IR, which metadata never declares, is read from its serialized declaration.
#[test]
fn only_a_class_a_compiler_plugin_added_is_read_from_its_serialized_declaration() {
    use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass, KlibIrMember};

    let class_tree = |name: &str, origin: &str| {
        let mut arena = KlibIrArena::default();
        let mut declaration = base(public_symbol(
            KlibIrSymbolKind::Class,
            KlibPublicIdSignature::classifier(type_name(&format!("demo/{name}"))),
        ));
        declaration.origin = origin.to_owned();
        // `OBJECT`, the kind a plugin's singleton class has.
        declaration.flags = 5 << 6;
        let class = arena.push_class(KlibIrClass {
            base: declaration,
            name: name.to_owned(),
            this_receiver: None,
            type_parameters: Vec::new(),
            supertypes: Vec::new(),
            members: Vec::new(),
            value_class_representation: None,
            sealed_subclasses: Vec::new(),
        });
        KlibIrDeclarationTree {
            arena,
            declaration: KlibIrMember::Class(class),
        }
    };
    let demo = demo_package::demo_with(
        &[],
        vec![
            class_tree("Declared", "DEFINED"),
            class_tree("Added", "GENERATED[fixture.Plugin]"),
        ],
        |_, _| None,
    );
    let signature =
        |name: &str| KlibPublicIdSignature::classifier(type_name(&format!("demo/{name}")));
    let plugin_added = |name: &str| {
        demo.bodies
            .class_header("demo", &signature(name))
            .ok()
            .flatten()
            .map(|(_, class)| class.base.generated_by_plugin())
    };
    assert_eq!(plugin_added("Declared"), Some(false));
    assert_eq!(plugin_added("Added"), Some(true));
    assert_eq!(plugin_added("Absent"), None);
    let contract = crate::klib_lowering::serialized_class_contract(
        &demo.bodies,
        "demo",
        &signature("Added"),
        type_name("demo/Added"),
    )
    .expect("the plugin-added class's serialized contract");
    assert_eq!(contract.classifier, type_name("demo/Added"));
    assert_eq!(contract.module, "demo");
}

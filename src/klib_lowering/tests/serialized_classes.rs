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

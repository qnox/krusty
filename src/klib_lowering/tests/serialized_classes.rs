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

/// Library metadata publishes `kotlin.Unit`; it publishes no class a compiler plugin added to the
/// library's IR, so such a class has its serialized declaration as its one contract.
#[test]
fn a_class_only_the_serialized_ir_declares_is_not_published() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    assert!(libraries.publishes_klib_class(type_name("kotlin/Unit")));
    assert!(!libraries.publishes_klib_class(type_name("kotlin/NoSuchClass")));
}

/// A singleton class the serialized IR declares is read from its serialized declaration whatever
/// origin the serializer recorded: the Compose runtime's `ComposableSingletons` objects are
/// `DEFINED`, not generated.
#[test]
fn a_serialized_singleton_has_a_contract_under_the_defined_origin() {
    use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass, KlibIrMember};

    let mut arena = KlibIrArena::default();
    let mut declaration = base(public_symbol(
        KlibIrSymbolKind::Class,
        KlibPublicIdSignature::classifier(type_name("demo/Singletons")),
    ));
    // `OBJECT`, the kind of a plugin's singleton class.
    declaration.flags = 5 << 6;
    let class = arena.push_class(KlibIrClass {
        base: declaration,
        name: "Singletons".to_owned(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members: Vec::new(),
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    let demo = demo_package::demo_with(
        &[],
        vec![KlibIrDeclarationTree {
            arena,
            declaration: KlibIrMember::Class(class),
        }],
        |_, _| None,
    );
    let contract = crate::klib_lowering::serialized_class_contract(
        &demo.bodies,
        "demo",
        &KlibPublicIdSignature::classifier(type_name("demo/Singletons")),
        type_name("demo/Singletons"),
    )
    .expect("the serialized singleton's contract");
    assert_eq!(contract.classifier, type_name("demo/Singletons"));
    assert_eq!(contract.module, "demo");
}

/// The constructor of a plugin's singleton is public (Compose's `ComposableSingletons` objects
/// are), so the object's declared-instances constructor is authenticated by taking no value, not
/// by being private.
#[test]
fn a_plugin_singleton_with_a_public_constructor_authenticates_as_its_instance_constructor() {
    use crate::metadata::klib_ir::tree::{
        KlibIrArena, KlibIrBody, KlibIrClass, KlibIrFunction, KlibIrMember, KlibIrNullability,
        KlibIrType,
    };

    let class_symbol = KlibPublicIdSignature::classifier(type_name("demo/Singletons"));
    let mut arena = KlibIrArena::default();
    let result = arena.push_type(KlibIrType::Simple {
        classifier: public_symbol(KlibIrSymbolKind::Class, class_symbol.clone()),
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    let constructor = arena.push_function(KlibIrFunction {
        base: crate::metadata::klib_ir::tree::KlibIrDeclarationBase {
            // Public.
            flags: 3 << 1,
            ..base(public_symbol(
                KlibIrSymbolKind::Constructor,
                demo_package::operator(&["demo"], Some("Singletons"), "<init>", &[]).0,
            ))
        },
        name: "<init>".into(),
        constructor: true,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: Vec::new(),
        return_type: result,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(Vec::new())),
    });
    let mut declaration = base(public_symbol(KlibIrSymbolKind::Class, class_symbol.clone()));
    declaration.flags = 5 << 6;
    let class = arena.push_class(KlibIrClass {
        base: declaration,
        name: "Singletons".to_owned(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members: vec![KlibIrMember::Function(constructor)],
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    let demo = demo_package::demo_with(
        &[],
        vec![KlibIrDeclarationTree {
            arena,
            declaration: KlibIrMember::Class(class),
        }],
        |_, _| None,
    );
    let contract = crate::klib_lowering::serialized_class_contract(
        &demo.bodies,
        "demo",
        &class_symbol,
        type_name("demo/Singletons"),
    )
    .expect("the serialized singleton's contract");
    let header = crate::klib_lowering::class_headers::authenticate_declared_instances_constructor(
        &contract,
        &demo.bodies,
    );
    assert!(
        matches!(header, Ok(Some(_))),
        "a public constructor taking no value is the object's instance constructor"
    );
}

/// A member is unpublished when it is private or internal, or a member of an internal class. A
/// public member of a public class is published, so a provider records it; the walk freezes what a
/// provider records and leaves out only an unpublished member that has no record.
#[test]
fn a_member_is_unpublished_by_its_own_or_its_class_visibility() {
    use crate::klib_lowering::is_unpublished_member;
    let (internal, private, public) = (0_u64, 1_u64 << 1, 3_u64 << 1);
    assert!(!is_unpublished_member(public, public));
    assert!(is_unpublished_member(private, public));
    assert!(is_unpublished_member(internal, public));
    assert!(is_unpublished_member(public, internal));
}

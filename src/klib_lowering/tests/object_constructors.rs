//! An object a compiler plugin adds to a library has no provider record, so the class's own
//! primary constructor is what authenticates its creation. kotlinc declares an object's
//! constructor private, but a plugin's generated object, such as Compose's `ComposableSingletons`
//! classes, declares it public; both are the object's only constructor and take no value.

use super::super::decline::KlibBodyDeclineReason;
use super::class_headers::authenticate_declared_instances_constructor;
use super::demo_package::{demo_with, operator, Demo, T};
use super::{base, local_symbol, public_symbol};
use crate::libraries::{KlibBodyClassContract, KlibBodyClassParameters, TypeKind};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrClass, KlibIrDeclarationBase, KlibIrFunction, KlibIrMember,
    KlibIrNullability, KlibIrParameter, KlibIrType,
};
use crate::metadata::klib_ir::{KlibIrDeclarationTree, KlibIrSymbolKind};
use crate::metadata::semantic::KotlinModality;
use crate::types::{type_name, TypeName};

/// Class flags whose kind bits name an object.
const OBJECT_CLASS: u64 = 5 << 6;
/// Declaration flags of a private declaration.
const PRIVATE: u64 = 1 << 1;

fn singleton() -> TypeName {
    type_name("demo/Singleton")
}

fn constructor_signature(values: &[T]) -> KlibPublicIdSignature {
    let arguments = values
        .iter()
        .map(|value| value.kotlin())
        .collect::<Vec<_>>();
    operator(&["demo"], Some("Singleton"), "<init>", &arguments).0
}

/// `object Singleton`, whose primary constructor takes `values` and carries `visibility` flags.
fn singleton_tree(visibility: u64, values: &[T]) -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let own = arena.push_type(KlibIrType::Simple {
        classifier: public_symbol(
            KlibIrSymbolKind::Class,
            KlibPublicIdSignature::classifier(singleton()),
        ),
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    let parameters = values
        .iter()
        .enumerate()
        .map(|(slot, value)| {
            let ty = arena.push_type(value.klib());
            KlibIrParameter {
                base: base(local_symbol(
                    KlibIrSymbolKind::ValueParameter,
                    slot as u32 + 4,
                )),
                name: format!("value{slot}"),
                ty,
                vararg_element_type: None,
                default_value: None,
            }
        })
        .collect();
    let primary = arena.push_function(KlibIrFunction {
        base: KlibIrDeclarationBase {
            flags: visibility,
            ..base(public_symbol(
                KlibIrSymbolKind::Constructor,
                constructor_signature(values),
            ))
        },
        name: "<init>".into(),
        constructor: true,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: parameters,
        return_type: own,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: None,
    });
    let class = arena.push_class(KlibIrClass {
        base: KlibIrDeclarationBase {
            flags: OBJECT_CLASS,
            ..base(public_symbol(
                KlibIrSymbolKind::Class,
                KlibPublicIdSignature::classifier(singleton()),
            ))
        },
        name: "Singleton".into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members: vec![KlibIrMember::Function(primary)],
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    }
}

fn singleton_contract(values: &[T]) -> KlibBodyClassContract {
    KlibBodyClassContract {
        module: "demo".into(),
        signature: KlibPublicIdSignature::classifier(singleton()),
        classifier: singleton(),
        parameters: KlibBodyClassParameters {
            formals: Box::default(),
            bounds: Box::default(),
            variances: Box::default(),
            own_count: 0,
        },
        kind: TypeKind::Object,
        modality: KotlinModality::Final,
        is_value: false,
        is_inner: false,
        is_expect: false,
        is_external: false,
        primary_constructor: Some(constructor_signature(values)),
        compiled_constructors: Default::default(),
        struct_type: None,
    }
}

fn library(visibility: u64, values: &[T]) -> Demo {
    demo_with(&[], vec![singleton_tree(visibility, values)], |_, _| None)
}

#[test]
fn an_object_s_private_constructor_authenticates_its_creation() {
    let demo = library(PRIVATE, &[]);
    let contract = singleton_contract(&[]);
    let header = authenticate_declared_instances_constructor(&contract, &demo.bodies)
        .expect("a private constructor of an object")
        .expect("an object declares its instances");
    assert!(header.function.regular_parameters.is_empty());
}

#[test]
fn a_plugin_object_s_public_constructor_authenticates_its_creation() {
    let demo = library(0, &[]);
    let contract = singleton_contract(&[]);
    let header = authenticate_declared_instances_constructor(&contract, &demo.bodies)
        .expect("a public constructor of a plugin-generated object")
        .expect("an object declares its instances");
    assert!(header.function.regular_parameters.is_empty());
}

#[test]
fn an_object_constructor_taking_a_value_is_rejected_whatever_its_visibility() {
    for visibility in [PRIVATE, 0] {
        let demo = library(visibility, &[T::Int]);
        let declined = authenticate_declared_instances_constructor(
            &singleton_contract(&[T::Int]),
            &demo.bodies,
        )
        .map(|_| ())
        .expect_err("an object's constructor takes no value");
        assert!(
            matches!(
                &declined,
                KlibBodyDeclineReason::SignatureMismatch(detail)
                    if detail == "a primary constructor is not its class's constructor, private for an enum class and taking no value for an object"
            ),
            "{declined:?}"
        );
    }
}

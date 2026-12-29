use super::{validate_declared_instances_constructor_shape, KlibBodyDeclineReason};
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::klib_lowering::{class_headers, serialized_class_contract};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::KlibIrParameter;
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::declaration_visibility;
use crate::symbol_source::SymbolSource;
use crate::types::{type_name, Visibility};

#[test]
fn a_serialized_only_singleton_uses_its_declared_public_constructor() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/klib_compiled_property/compiledProperty.klib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let classifier = type_name("fixture/compiledproperty/ComposableSingletons$SlotsKt");
    assert!(libraries.classifier(classifier).is_none());
    // `$` is a character of this top-level class's name, not a nesting separator.
    let signature = KlibPublicIdSignature::from_rendered(
        "fixture.compiledproperty/ComposableSingletons$SlotsKt|null[0]",
    )
    .expect("the class's serialized signature");
    let mut contract = serialized_class_contract::serialized_class_contract(
        bodies,
        "compiledProperty",
        &signature,
        classifier,
    )
    .expect("the producer generates this singleton in serialized IR");

    let header = class_headers::authenticate_declared_instances_constructor(&contract, bodies)
        .unwrap()
        .expect("the public zero-argument constructor is the singleton initializer");
    assert_eq!(
        declaration_visibility(header.function.base.flags),
        Visibility::Public
    );
    assert!(header.function.regular_parameters.is_empty());

    let expected_error = KlibBodyDeclineReason::SignatureMismatch(
        "a primary constructor disagrees with its declared singleton or enum shape".into(),
    );
    let mut malformed = header.function.clone();
    malformed.extension_receiver = Some(KlibIrParameter {
        base: crate::metadata::klib_ir::tree::KlibIrDeclarationBase {
            symbol: KlibIrSymbol {
                kind: KlibIrSymbolKind::ValueParameter,
                signature: KlibIrSignature::FileLocal {
                    file: 0,
                    slot: u32::MAX,
                },
            },
            ..header.function.base.clone()
        },
        name: "receiver".into(),
        ty: header.function.return_type,
        vararg_element_type: None,
        default_value: None,
    });
    assert_eq!(
        validate_declared_instances_constructor_shape(&contract, header.class, &malformed),
        Err(expected_error.clone()),
    );

    contract.primary_constructor_visibility = Some(Visibility::Private);
    let error = class_headers::authenticate_declared_instances_constructor(&contract, bodies)
        .err()
        .expect("a different declared visibility cannot authorize this constructor");
    assert_eq!(error, expected_error);
}

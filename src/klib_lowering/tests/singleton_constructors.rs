use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::klib_lowering::{class_headers, serialized_class_contract};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::semantic::declaration_visibility;
use crate::types::{type_name, Visibility};

#[test]
fn a_serialized_only_singleton_uses_its_declared_public_constructor() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_compiled_property/compiledProperty.klib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let classifier = type_name("fixture/compiledproperty/ComposableSingletons$SlotsKt");
    let signature = KlibPublicIdSignature::classifier(classifier);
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

    contract.primary_constructor_visibility = Some(Visibility::Private);
    let error = class_headers::authenticate_declared_instances_constructor(&contract, bodies)
        .err()
        .expect("a different declared visibility cannot authorize this constructor");
    assert_eq!(
        error,
        super::KlibBodyDeclineReason::SignatureMismatch(
            "a primary constructor disagrees with its declared singleton or enum shape".into(),
        ),
    );
}

use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::klib_lowering::accessor_calls::authenticate_export;
use crate::klib_lowering::class_headers;
use crate::klib_lowering::decline::KlibBodyDeclineReason;
use crate::klib_lowering::function_lowering::{
    raw_function_header_with_class, selected_function_header, HeaderPurpose,
};
use crate::symbol_source::SymbolSource;
use crate::types::{type_name, Ty, TyKind};

#[test]
fn the_compiled_property_and_reader_retain_the_producers_physical_callback() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/klib_compiled_property/compiledProperty.klib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let class = libraries
        .classifier(type_name("fixture/compiledproperty/Slots"))
        .unwrap();
    let [property] = class.declared_callables["content"].properties() else {
        panic!("one declared property");
    };
    let getter = libraries
        .external_callable(property.getter.external_identity.unwrap())
        .unwrap();
    let setter = libraries
        .external_callable(property.setter.as_ref().unwrap().external_identity.unwrap())
        .unwrap();
    let getter = getter.klib_body_callable().unwrap();
    let setter = setter.klib_body_callable().unwrap();
    let bodies = libraries.declaration_bodies();

    let source = getter.ret();
    let TyKind::Fun(callback) = source.kind() else {
        panic!("the provider publishes a source function type");
    };
    assert!(callback.params.is_empty());
    assert_eq!(callback.ret, Ty::Unit);
    assert_eq!(callback.annotations.len(), 1);
    assert_eq!(
        callback.annotations[0].annotation,
        type_name("androidx/compose/runtime/Composable")
    );
    assert_eq!(setter.params(), [source]);

    let physical = Ty::fun(
        vec![Ty::obj("androidx/compose/runtime/Composer"), Ty::Int],
        Ty::Unit,
    );
    let read = authenticate_export(getter, bodies).unwrap().unwrap();
    let write = authenticate_export(setter, bodies).unwrap().unwrap();
    assert_eq!(read.ret, physical);
    assert_eq!(read.params, []);
    assert!(!read.write);
    assert_eq!(write.params, [physical]);
    assert_eq!(write.ret, Ty::Unit);
    assert!(write.write);

    let [reader] = class.declared_callables["read"].functions() else {
        panic!("one ordinary reader function");
    };
    let reader = libraries
        .external_callable(reader.callable.external_identity.unwrap())
        .unwrap();
    let reader = reader.klib_body_callable().unwrap();
    assert_eq!(reader.ret(), source);
    let (arena, function) = bodies.function(reader.identity()).unwrap();
    let header = selected_function_header(
        reader,
        HeaderPurpose::External,
        arena,
        function,
        Some(bodies),
    )
    .unwrap();
    assert_eq!(header.ret(), physical);

    let header = class_headers::authenticate(getter, bodies).unwrap();
    let (_, setter_ir) = bodies.function(setter.identity()).unwrap();
    let mut invalid = (*header.function).clone();
    invalid.return_type = setter_ir.return_type;
    assert_eq!(
        raw_function_header_with_class(
            Some(getter),
            HeaderPurpose::External,
            header.arena,
            &invalid,
            header.types,
        )
        .err(),
        Some(KlibBodyDeclineReason::SignatureMismatch(
            "the serialized result disagrees with the provider's compiled entry".to_owned()
        )),
    );
}

//! The source-shaped parameter facts of a compiled Compose interface.

use std::path::Path;

use super::super::{KlibLibraries, KlibLibraryInput};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, Ty, TyKind};

#[test]
fn a_compiled_interface_publishes_composable_parameter_flags() {
    // Built with kotlinc-wasm 2.5.0 and its official Compose plugin against runtime 1.12.1.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_composable_parameter_flags/host.klib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(fixture)])
        .expect("open Compose fixture");
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("fixture/composeflags")),
        "Host",
    );
    let host = symbols
        .classifier
        .as_ref()
        .expect("published Host interface");
    assert!(host.is_interface());

    let composable = type_name(crate::libraries::COMPOSABLE_ANNOTATION);
    for (name, expected_annotations, expected_flags) in [
        ("install", &[composable][..], [true]),
        ("installPlain", &[][..], [false]),
    ] {
        let declared = host.declared_callables.get(name).expect("published member");
        let [function] = declared.functions() else {
            panic!("one declaration for {name}");
        };
        let parameters = function.semantic_params();
        let [content] = parameters.as_ref() else {
            panic!("one source parameter for {name}");
        };
        let TyKind::Fun(signature) = content.kind() else {
            panic!("the content parameter is a function type");
        };
        assert!(signature.params.is_empty());
        assert_eq!(signature.ret, Ty::Unit);
        assert_eq!(
            signature.type_annotations().collect::<Vec<_>>(),
            expected_annotations
        );

        let identity = function
            .callable
            .external_identity
            .expect("published identity");
        let realization = libraries
            .external_callable(identity)
            .expect("published callable facts");
        assert_eq!(realization.composable_parameters, expected_flags);
    }
}

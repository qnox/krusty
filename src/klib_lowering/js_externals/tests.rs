use super::*;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::libraries::KlibDeclarationSignature;
use crate::symbol_source::SymbolNamespace;
use crate::types::type_name;

#[test]
fn a_serialized_caller_authenticates_the_external_getter_and_method_it_names() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_wasm_js_external/host.klib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture/host")), "send");
    let [send] = symbols.callables.functions() else {
        panic!("one checked caller");
    };
    let send = libraries
        .external_callable(send.callable.external_identity.unwrap())
        .unwrap();
    let send = send.klib_body_callable().unwrap();
    let bodies = libraries.declaration_bodies();
    let callees = crate::klib_lowering::emitted_body(bodies, send.identity()).callables;
    assert_eq!(callees.len(), 2);
    let mut getter = None;
    let mut method = None;
    for identity in callees {
        assert_eq!(identity.module, "host");
        let (_, realization) = libraries
            .external_callable_by_dependency(&identity)
            .unwrap();
        let declaration = authenticate(
            &libraries,
            bodies,
            realization.klib_body_callable().unwrap(),
        )
        .unwrap()
        .expect("an exact external JavaScript declaration");
        match identity.declaration {
            KlibDeclarationSignature::Accessor(signature) => {
                assert!(signature.property().matches_exact(
                    &["fixture", "host"],
                    &["browserBeacon"],
                    0x07357a468bec8974,
                    0,
                ));
                assert_eq!(signature.member_id(), 0x61759f339cb7bcb3);
                assert_eq!(signature.mask(), 0);
                assert!(getter.replace(declaration.operation).is_none());
            }
            KlibDeclarationSignature::Public(signature) => {
                assert!(signature.matches_exact(
                    &["fixture", "host"],
                    &["BrowserBeacon", "record"],
                    0x670122429bdd0261,
                    0,
                ));
                assert!(method.replace(declaration.operation).is_none());
            }
            other => panic!("unexpected serialized callee {other:?}"),
        }
    }
    assert_eq!(
        getter,
        Some(IrJsExternal {
            operation: IrJsExternalOperation::GlobalGet {
                name: "browserBeacon".into()
            },
            parameters: vec![],
            result: IrJsExternalType::Reference { nullable: false },
        })
    );
    assert_eq!(
        method,
        Some(IrJsExternal {
            operation: IrJsExternalOperation::Method {
                name: "record".into()
            },
            parameters: vec![
                IrJsExternalType::Reference { nullable: false },
                IrJsExternalType::Kotlin(Ty::String),
            ],
            result: IrJsExternalType::Kotlin(Ty::Int),
        })
    );
    assert!(authenticate(&libraries, bodies, send).unwrap().is_none());
}

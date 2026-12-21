use crate::compilation_target::CompilationTarget;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::KlibIrSignature;
use crate::symbol_source::SymbolSource;
use crate::types::type_name;

/// A member of a published class that the library serializes with a body but no provider records
/// (an internal or private one) is read as a private class member: only its class's bodies call it.
#[test]
fn a_member_with_no_provider_record_is_a_private_class_member_of_its_published_class() {
    let klibs = crate::conformance::plugin_corpus::named("compose")
        .klib_runtime_libraries(CompilationTarget::WasmJs)
        .expect("the compose runtime KLIB for wasm-js is provisioned");
    let path = klibs
        .into_iter()
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("runtime-wasm-js-"))
        })
        .expect("the compose runtime KLIBs include the wasm-js runtime");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)]).unwrap();
    let bodies = libraries.declaration_bodies();
    let class = libraries
        .klib_body_class_contract(type_name("androidx/compose/runtime/Recomposer"))
        .expect("the runtime publishes Recomposer");

    let (arena, header) = bodies
        .class_header(&class.module, &class.signature)
        .unwrap()
        .expect("the runtime serializes Recomposer");
    let mut internal = Vec::new();
    for member in &header.members {
        let KlibIrMember::Function(id) = member else {
            continue;
        };
        let function = arena.function(*id);
        let KlibIrSignature::Public(signature) = &function.base.symbol.signature else {
            continue;
        };
        let identity = KlibDependencyCallable {
            module: class.module.clone(),
            declaration: KlibDeclarationSignature::Public(signature.clone()),
        };
        let recorded = libraries
            .external_callable_by_dependency(&identity)
            .is_some();
        if !recorded && function.body.is_some() {
            internal.push(identity);
        }
    }
    assert!(
        !internal.is_empty(),
        "Recomposer declares an internal member with a body that no provider records"
    );
    for identity in &internal {
        assert!(
            crate::klib_lowering::is_private_class_member(bodies, identity, &class),
            "{identity:?} is a member its class's own bodies emit"
        );
    }
}

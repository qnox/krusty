use crate::compilation_target::CompilationTarget;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::KlibIrSignature;
use crate::symbol_source::SymbolSource;
use crate::types::type_name;

/// A member of a published class that the library serializes with a body but no provider records
/// (an internal or private one) is read as a private class member: only its class's bodies call it.
/// The Compose runtime's wasm-js library, `Recomposer`'s contract, and every `Recomposer` member
/// the library serializes with a body but no provider records (an internal or private one).
///
/// A missing runtime fails the test that asks, so a green run proves the fixture was provisioned.
pub(crate) fn recomposer_unrecorded_members() -> (
    KlibLibraries,
    crate::libraries::KlibBodyClassContract,
    Vec<KlibDependencyCallable>,
) {
    // Two tests ask for the runtime at once and must not both download it: the first fetch fills
    // the cache while the second waits.
    static RUNTIME: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let path = RUNTIME.get_or_init(|| {
        crate::conformance::plugin_corpus::named("compose")
            .klib_runtime_libraries(CompilationTarget::WasmJs)
            .expect("the compose runtime KLIB for wasm-js is provisioned")
            .into_iter()
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("runtime-wasm-js-"))
            })
            .expect("the compose runtime KLIBs include the wasm-js runtime")
    });
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path.clone())]).unwrap();
    let class = libraries
        .klib_body_class_contract(type_name("androidx/compose/runtime/Recomposer"))
        .expect("the runtime publishes Recomposer");
    let mut internal = Vec::new();
    {
        let bodies = libraries.declaration_bodies();
        let (arena, header) = bodies
            .class_header(&class.module, &class.signature)
            .unwrap()
            .expect("the runtime serializes Recomposer");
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
    }
    assert!(
        !internal.is_empty(),
        "Recomposer declares an internal member with a body that no provider records"
    );
    (libraries, class, internal)
}

/// A member of a published class that the library serializes with a body but no provider records
/// (an internal or private one) is read as a private class member: only its class's bodies call it.
#[test]
fn a_member_with_no_provider_record_is_a_private_class_member_of_its_published_class() {
    let (libraries, class, internal) = recomposer_unrecorded_members();
    let bodies = libraries.declaration_bodies();
    for identity in &internal {
        assert!(
            crate::klib_lowering::is_private_class_member(bodies, identity, &class),
            "{identity:?} is a member its class's own bodies emit"
        );
    }
}

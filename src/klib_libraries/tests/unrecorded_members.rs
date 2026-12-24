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

/// A kotlinc-native library whose public class has internal and private members with bodies, and a
/// second class of the same library. The emission walk applies its unpublished-member rule to a
/// member no provider records, but the rule reads the member's declaration and its class, not a
/// record, so these non-public members stand in for the ones a runtime library once left
/// unrecorded. The distribution is required: a missing one fails the test that asks.
pub(crate) fn non_public_member_library() -> (
    KlibLibraries,
    crate::libraries::KlibBodyClassContract,
    crate::libraries::KlibBodyClassContract,
    Vec<KlibDependencyCallable>,
) {
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .map(std::path::PathBuf::from)
        .expect("the Kotlin/Native distribution is provisioned");
    let library = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_internal_member/holder.klib");
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            crate::klib_libraries::KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the serialized library");
    let holder = libraries
        .klib_body_class_contract(type_name("fixture/Holder"))
        .expect("the library publishes Holder");
    let other = libraries
        .klib_body_class_contract(type_name("fixture/Other"))
        .expect("the library publishes Other");
    let mut members = Vec::new();
    {
        let bodies = libraries.declaration_bodies();
        let (arena, header) = bodies
            .class_header(&holder.module, &holder.signature)
            .unwrap()
            .expect("the library serializes Holder");
        for member in &header.members {
            let KlibIrMember::Function(id) = member else {
                continue;
            };
            let function = arena.function(*id);
            let KlibIrSignature::Public(signature) = &function.base.symbol.signature else {
                continue;
            };
            if function.body.is_some()
                && crate::metadata::semantic::declaration_visibility(function.base.flags)
                    != crate::types::Visibility::Public
            {
                members.push(KlibDependencyCallable {
                    module: holder.module.clone(),
                    declaration: KlibDeclarationSignature::Public(signature.clone()),
                });
            }
        }
    }
    (libraries, holder, other, members)
}

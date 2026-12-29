//! KLIB provider setups that tests here and in the crates above share.

use super::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::KlibIrSignature;
use crate::symbol_source::SymbolSource;
use crate::types::type_name;

pub fn target_stdlib(
    target: crate::compilation_target::CompilationTarget,
) -> Option<KlibLibraries> {
    let stdlib = crate::toolchain::kotlin_stdlib_klib(target)?;
    Some(
        KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            stdlib,
            match target {
                crate::compilation_target::CompilationTarget::Native => KlibStdlibSemantics::Native,
                crate::compilation_target::CompilationTarget::WasmJs
                | crate::compilation_target::CompilationTarget::WasmWasi => {
                    KlibStdlibSemantics::Wasm
                }
                crate::compilation_target::CompilationTarget::Js => KlibStdlibSemantics::Plain,
                crate::compilation_target::CompilationTarget::Jvm => return None,
            },
        )])
        .unwrap_or_else(|error| panic!("{error}")),
    )
}

pub fn native_stdlib() -> Option<KlibLibraries> {
    let libraries = target_stdlib(crate::compilation_target::CompilationTarget::Native);
    assert!(
        libraries.is_some() || std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
        "KRUSTY_REQUIRE_KLIB is set but no Kotlin/Native stdlib KLIB is provisioned"
    );
    libraries
}

/// The dependency identity the provider publishes for a selected callable, which selects it back.
pub fn assert_provider_identity(
    provider: &KlibLibraries,
    selected: crate::fir::ExternalCallableId,
) -> crate::libraries::KlibDependencyCallable {
    let declaration = provider.external_callable(selected).unwrap();
    let identity = declaration
        .dependency_callable
        .expect("an exact KLIB identity");
    let (rebound, declaration) = provider.external_callable_by_dependency(&identity).unwrap();
    assert_eq!(selected, rebound);
    assert_eq!(declaration.dependency_callable.as_ref(), Some(&identity));
    assert!(provider.is_platform_stdlib_dependency(&identity));
    identity
}

/// A kotlinc-native library whose public class has internal and private members with bodies, and a
/// second class of the same library. The emission walk applies its unpublished-member rule to a
/// member no provider records, but the rule reads the member's declaration and its class, not a
/// record, so these non-public members stand in for the ones a runtime library once left
/// unrecorded. The distribution is required: a missing one fails the test that asks.
pub fn non_public_member_library() -> (
    KlibLibraries,
    crate::libraries::KlibBodyClassContract,
    crate::libraries::KlibBodyClassContract,
    Vec<KlibDependencyCallable>,
) {
    let root = crate::toolchain::environment_kotlin_native_distribution()
        .expect("the Kotlin/Native distribution is provisioned");
    let library = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_internal_member/holder.klib");
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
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

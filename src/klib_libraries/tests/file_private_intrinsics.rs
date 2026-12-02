//! A top-level function private to its file that the Wasm stdlib spells as one compiler operation,
//! such as the `@WasmOp("I32_DIV_U")` function the unsigned division of 2.5 calls.

use super::*;
use crate::compilation_target::CompilationTarget;
use crate::libraries::KlibDeclarationSignature;

/// Each authenticated file-private operation is reachable by the file-local identity a body names
/// it by, as an external handle that realizes exactly the authenticated operation, so a call of it
/// is an ordinary external call and its marker body is never lowered.
#[test]
fn file_private_wasm_operations_have_exact_provider_handles() {
    for target in [CompilationTarget::WasmJs, CompilationTarget::WasmWasi] {
        let path =
            crate::toolchain::kotlin_stdlib_klib_or_reason(target).unwrap_or_else(|reason| {
                panic!("the exact target stdlib must be provisioned: {reason}")
            });
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            path,
            KlibStdlibSemantics::Wasm,
        )])
        .unwrap();
        for callable in libraries.intrinsic_facts().all_callables() {
            if !matches!(
                callable.identity().declaration,
                KlibDeclarationSignature::FileLocal { .. }
            ) {
                continue;
            }
            let (_, realization) = libraries
                .external_callable_by_dependency(callable.identity())
                .unwrap_or_else(|| {
                    panic!(
                        "{target:?}: no provider handle for {:?}",
                        callable.identity()
                    )
                });
            assert_eq!(
                realization.callable.compiler_intrinsic,
                Some(callable.operation()),
                "{target:?}: {:?}",
                callable.identity()
            );
            assert_eq!(
                realization.dependency_callable.as_ref(),
                Some(callable.identity()),
                "{target:?}"
            );
        }
    }
}

use super::*;
use crate::compilation_target::CompilationTarget;
use crate::klib_libraries::fixtures::assert_provider_identity;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

#[test]
fn each_target_stdlib_selects_its_internal_coroutine_base_class() {
    let mut checked = 0;
    for (target, semantics, class, owner, entry, takes_result) in [
        (
            CompilationTarget::WasmJs,
            KlibStdlibSemantics::Wasm,
            "kotlin/coroutines/CoroutineImpl",
            "kotlin/coroutines/CoroutineImpl",
            "doResume",
            false,
        ),
        (
            CompilationTarget::WasmWasi,
            KlibStdlibSemantics::Wasm,
            "kotlin/coroutines/CoroutineImpl",
            "kotlin/coroutines/CoroutineImpl",
            "doResume",
            false,
        ),
        (
            CompilationTarget::Native,
            KlibStdlibSemantics::Native,
            "kotlin/coroutines/native/internal/ContinuationImpl",
            "kotlin/coroutines/native/internal/BaseContinuationImpl",
            "invokeSuspend",
            true,
        ),
    ] {
        let Some(stdlib) = crate::toolchain::kotlin_stdlib_klib(target) else {
            assert!(
                std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
                "the exact {target:?} stdlib is required"
            );
            continue;
        };
        checked += 1;
        let provider = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
            .expect("open the configured target stdlib");
        let runtime = selected(&provider).expect("one exact coroutine runtime");
        let base = runtime.base.expect("the target stdlib's base class");
        assert_eq!(base.class, type_name(class), "{target:?}");
        assert_eq!(base.resume_entry_owner, type_name(owner), "{target:?}");
        assert_eq!(base.resume_entry_parameter.is_some(), takes_result);
        // A target whose entry takes no argument hands the resumed value over in inherited slots.
        assert_eq!(base.inbox.is_some(), !takes_result, "{target:?}");
        if let Some(inbox) = base.inbox {
            for (property, name) in [(inbox.result, "result"), (inbox.exception, "exception")] {
                assert_eq!(provider.external_property(property).unwrap().name, name);
            }
        }
        assert_eq!(
            provider
                .external_callable(base.resume_entry)
                .unwrap()
                .callable
                .name,
            entry
        );
        assert_provider_identity(&provider, base.constructor);
        assert_provider_identity(&provider, base.resume_entry);
    }
    assert!(checked > 0, "no target stdlib KLIB is provisioned");
}

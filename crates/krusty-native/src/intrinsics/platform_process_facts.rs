//! The `kotlin.native.Platform` process facts, mapped to the runtime functions in
//! `krusty_start.c` and `krusty_posix_process.c`.
//!
//! `Platform.availableProcessors` reads two bodyless stdlib declarations: the
//! `KOTLIN_NATIVE_AVAILABLE_PROCESSORS` override, which is absent unless set, and the count of
//! processors the process may use.

use super::{classifier_is, FunctionSignature};
use krusty::types::Ty;

pub(super) fn runtime_function(signature: FunctionSignature<'_>) -> Option<String> {
    match (
        signature.name,
        signature.params,
        signature.ret.canonical_semantic(),
    ) {
        ("Platform_getAvailableProcessorsEnv", [], text)
            if text.is_nullable() && classifier_is(text.non_null(), "kotlin/String") =>
        {
            Some("kt_platform_available_processors_env".to_string())
        }
        ("Platform_getAvailableProcessors", [], Ty::Int) => {
            Some("kt_platform_available_processors".to_string())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DeclarationOwner, SemanticCallableOwner};
    use super::*;

    fn package(path: &str) -> DeclarationOwner {
        let physical = krusty::types::type_name(path);
        DeclarationOwner {
            physical,
            semantic: Some(SemanticCallableOwner::Package(physical)),
        }
    }

    fn function<'a>(
        owner: DeclarationOwner,
        name: &'a str,
        params: &'a [Ty],
        ret: Ty,
    ) -> FunctionSignature<'a> {
        FunctionSignature::new(owner, name, params, ret)
    }

    #[test]
    fn platform_process_facts_are_matched_by_their_whole_declaration() {
        let read = |name, ret| runtime_function(function(package("kotlin/native"), name, &[], ret));
        assert_eq!(
            read("Platform_getAvailableProcessors", Ty::Int).as_deref(),
            Some("kt_platform_available_processors")
        );
        assert_eq!(
            read(
                "Platform_getAvailableProcessorsEnv",
                Ty::nullable(Ty::String)
            )
            .as_deref(),
            Some("kt_platform_available_processors_env")
        );
        // The override is optional: a non-null `String` is not that declaration.
        assert_eq!(read("Platform_getAvailableProcessorsEnv", Ty::String), None);
        assert_eq!(read("Platform_getAvailableProcessors", Ty::Long), None);
    }
}

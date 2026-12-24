//! The stdlib's bodyless `kotlin.native` and `kotlin.native.internal` declarations, mapped to the
//! runtime functions that answer them.
//!
//! `Platform.availableProcessors` reads two of them (`krusty_start.c`, `krusty_posix_process.c`):
//! the `KOTLIN_NATIVE_AVAILABLE_PROCESSORS` override, which is absent unless set, and the count of
//! processors the process may use. The number parsers are `krusty_rt.c`'s.

use super::{classifier_is, FunctionSignature};
use krusty::types::Ty;

pub(super) fn runtime_function(signature: FunctionSignature<'_>) -> Option<String> {
    let in_internal = signature.owner.package_matches("kotlin/native/internal");
    match (
        signature.name,
        signature.params,
        signature.ret.canonical_semantic(),
    ) {
        ("Platform_getAvailableProcessorsEnv", [], text)
            if !in_internal
                && text.is_nullable()
                && classifier_is(text.non_null(), "kotlin/String") =>
        {
            Some("kt_platform_available_processors_env".to_string())
        }
        ("Platform_getAvailableProcessors", [], Ty::Int) if !in_internal => {
            Some("kt_platform_available_processors".to_string())
        }
        ("parseDoubleImpl", [digits, Ty::Int], Ty::Double)
            if in_internal && classifier_is(*digits, "kotlin/String") =>
        {
            Some("kt_parse_double_impl".to_string())
        }
        ("parseFloatImpl", [digits, Ty::Int], Ty::Float)
            if in_internal && classifier_is(*digits, "kotlin/String") =>
        {
            Some("kt_parse_float_impl".to_string())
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

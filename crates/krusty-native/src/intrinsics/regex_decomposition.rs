//! The `kotlin.text.regex` canonical-decomposition externals, mapped to the runtime functions in
//! `krusty_regex_decomposition.c`.

use super::{classifier_is, FunctionSignature};
use krusty::types::Ty;

pub(super) fn runtime_function(signature: FunctionSignature<'_>) -> Option<String> {
    match (
        signature.name,
        signature.params,
        signature.ret.canonical_semantic(),
    ) {
        ("getCanonicalClassInternal", [Ty::Int], Ty::Int) => {
            Some("kt_regex_canonical_class".to_string())
        }
        ("hasSingleCodepointDecompositionInternal", [Ty::Int], Ty::Boolean) => {
            Some("kt_regex_has_single_codepoint_decomposition".to_string())
        }
        ("getDecompositionInternal", [Ty::Int], ret)
            if ret.is_nullable() && classifier_is(ret, "kotlin/IntArray") =>
        {
            Some("kt_regex_decomposition".to_string())
        }
        ("decomposeString", [input, Ty::Int, output], Ty::Int)
            if classifier_is(*input, "kotlin/IntArray")
                && classifier_is(*output, "kotlin/IntArray") =>
        {
            Some("kt_regex_decompose_string".to_string())
        }
        ("decomposeCodePoint", [Ty::Int, output, Ty::Int], Ty::Int)
            if classifier_is(*output, "kotlin/IntArray") =>
        {
            Some("kt_regex_decompose_code_point".to_string())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intrinsics::DeclarationOwner;
    use krusty::types::SemanticCallableOwner;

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
    fn regex_decomposition_seams_match_by_whole_declaration() {
        let int_array = Ty::obj("kotlin/IntArray");
        let nullable_int_array = Ty::nullable(int_array);
        let seam = |name: &str, params: &[Ty], ret| {
            runtime_function(function(package("kotlin/text/regex"), name, params, ret))
        };
        assert_eq!(
            seam("getCanonicalClassInternal", &[Ty::Int], Ty::Int).as_deref(),
            Some("kt_regex_canonical_class")
        );
        assert_eq!(
            seam(
                "hasSingleCodepointDecompositionInternal",
                &[Ty::Int],
                Ty::Boolean
            )
            .as_deref(),
            Some("kt_regex_has_single_codepoint_decomposition")
        );
        assert_eq!(
            seam("getDecompositionInternal", &[Ty::Int], nullable_int_array).as_deref(),
            Some("kt_regex_decomposition")
        );
        assert_eq!(
            seam("decomposeString", &[int_array, Ty::Int, int_array], Ty::Int).as_deref(),
            Some("kt_regex_decompose_string")
        );
        assert_eq!(
            seam(
                "decomposeCodePoint",
                &[Ty::Int, int_array, Ty::Int],
                Ty::Int
            )
            .as_deref(),
            Some("kt_regex_decompose_code_point")
        );
        assert_eq!(
            seam("getDecompositionInternal", &[Ty::Int], int_array),
            None
        );
        assert_eq!(
            seam(
                "decomposeString",
                &[Ty::String, Ty::Int, int_array],
                Ty::Int
            ),
            None
        );
        assert_eq!(
            seam(
                "decomposeCodePoint",
                &[Ty::Int, int_array, Ty::Int],
                Ty::Long
            ),
            None
        );
    }
}

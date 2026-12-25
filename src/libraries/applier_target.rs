//! The applier scheme a Compose compiler records on a compiled declaration.

use crate::types::TypeName;

const INFERRED_TARGET: &str = "androidx/compose/runtime/ComposableInferredTarget";
const TARGET: &str = "androidx/compose/runtime/ComposableTarget";

/// The applier scheme recorded on a compiled declaration: the `scheme` of its
/// `@ComposableInferredTarget`, which a function whose composable lambdas it bound to an applier
/// carries, or else `@ComposableTarget`'s `applier` as the one-applier scheme `[applier]`.
/// `string_argument` reads the named string argument of the declaration's annotation of a class,
/// from whichever form the provider's compiled declaration keeps its annotations in.
pub fn compiled_target_scheme(
    string_argument: impl Fn(TypeName, &str) -> Option<String>,
) -> Option<Box<str>> {
    string_argument(crate::types::type_name(INFERRED_TARGET), "scheme")
        .map(Box::from)
        .or_else(|| {
            string_argument(crate::types::type_name(TARGET), "applier")
                .map(|applier| format!("[{applier}]").into())
        })
}

#[cfg(test)]
mod tests {
    use super::compiled_target_scheme;
    use crate::types::type_name;

    #[test]
    fn an_inferred_scheme_wins_over_a_declared_applier() {
        let scheme = compiled_target_scheme(|annotation, argument| {
            match (annotation == type_name("androidx/compose/runtime/ComposableInferredTarget"))
                .then_some(argument)
            {
                Some("scheme") => Some("[0[0]]".to_owned()),
                _ => Some("x".to_owned()),
            }
        });
        assert_eq!(scheme.as_deref(), Some("[0[0]]"));
    }

    #[test]
    fn a_declared_applier_is_a_one_applier_scheme() {
        let scheme = compiled_target_scheme(|annotation, argument| {
            (annotation == type_name("androidx/compose/runtime/ComposableTarget")
                && argument == "applier")
                .then(|| "x".to_owned())
        });
        assert_eq!(scheme.as_deref(), Some("[x]"));
    }

    #[test]
    fn a_declaration_without_either_has_none() {
        assert_eq!(compiled_target_scheme(|_, _| None), None);
    }
}

//! A bare `is Child` on a nullable nested `Base<T>?` uses the outer class's type argument.

use super::common;
use super::diagnostics_parity_support::errors;

const PROGRAM: &str = include_str!("box_regressions/NullableNestedSmartCastTypeArgument.kt");

#[test]
fn a_nullable_nested_smart_cast_uses_the_outer_type_argument() {
    let result =
        common::compiler_diagnostics(&[("NullableNestedSmartCastTypeArgument.kt", PROGRAM)], &[]);
    let krusty = errors(&result.krusty_stderr);
    let reference = errors(&result.reference_stderr);
    assert_eq!(
        krusty.len(),
        reference.len(),
        "krusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(krusty.len(), 0, "{}", result.krusty_stderr);
    assert_eq!(krusty, reference);
    assert_eq!(errors(&result.krusty_stdout), []);
    assert_eq!(
        (result.krusty_code, result.reference_code),
        (0, 0),
        "krusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
}

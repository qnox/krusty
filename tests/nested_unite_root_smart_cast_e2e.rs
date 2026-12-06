//! A bare `is Element.UniteChild` on `Element<T>?` uses the enclosing class's type argument.

use super::common;
use super::diagnostics_parity_support::errors;

const PROGRAM: &str = include_str!("box_regressions/NestedUniteRootSmartCast.kt");

#[test]
fn a_nested_unite_child_smart_cast_uses_the_enclosing_type_argument() {
    let result = common::compiler_diagnostics(&[("NestedUniteRootSmartCast.kt", PROGRAM)], &[]);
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

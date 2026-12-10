//! A function typealias stays bound when its right-hand side names a classifier this compile
//! never loaded. kotlinc 2.4.21 reports that classifier at the alias and does not report the
//! alias where a parameter uses it. A chain of function aliases whose components resolve runs.

use super::common;

#[test]
fn a_function_typealias_with_an_unresolved_component_matches_kotlinc() {
    let source = include_str!("fixtures/function_typealias_unresolved_component/FunctionAlias.kt");
    let result = common::compiler_diagnostics(&[("FunctionAlias.kt", source)], &[]);
    common::expect_identical_rejection(
        &result,
        "a function typealias whose right-hand side names an unloaded type",
    );
}

#[test]
fn a_nested_function_typealias_waits_for_a_later_sibling() {
    let source =
        include_str!("fixtures/function_typealias_unresolved_component/NestedFunctionAlias.kt");
    let result = common::compiler_diagnostics(&[("NestedFunctionAlias.kt", source)], &[]);
    common::expect_identical_rejection(
        &result,
        "a nested function typealias whose parameter names a later sibling alias",
    );
}

#[test]
fn a_function_typealias_keeps_an_unrelated_unresolved_result() {
    let source = include_str!("fixtures/function_typealias_unresolved_component/MixedAlias.kt");
    let result = common::compiler_diagnostics(&[("MixedAlias.kt", source)], &[]);
    common::expect_identical_rejection(
        &result,
        "a function typealias whose parameter is a diagnosed alias and whose result is unresolved",
    );
}

#[test]
fn a_function_typealias_chain_matches_kotlinc() {
    let source = include_str!("box_regressions/functionTypealiasChain.kt");
    common::expect_box_same_as_kotlinc(source, "FunctionTypealiasChain");
}

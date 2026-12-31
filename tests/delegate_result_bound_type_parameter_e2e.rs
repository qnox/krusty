//! A type parameter bounded by another, occurring only in the result, takes that variable's
//! solution: a `by map` property with no declared type has the map's value type.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/delegateResultBoundTypeParameter.kt");
const STEM: &str = "delegateResultBoundTypeParameter";

#[test]
fn a_result_only_type_parameter_is_solved_from_its_bound() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    for class in ["DelegateResultBoundTypeParameterKt", "C"] {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

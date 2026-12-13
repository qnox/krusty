use super::common;

/// A type variable that occurs under `in` and `out` positions of the declared result is bounded by
/// the expected type there (`R <: T <: Any?` for `Fn<in R, out Any?>`), not equated with it: two
/// different expected types in those positions are no conflict, and the variable is solved from
/// both bounds. Function types are the same, with contravariant parameters and covariant result.
#[test]
fn a_variable_in_contravariant_and_covariant_result_positions_is_solved_from_both_bounds() {
    let source = include_str!("box_regressions/variantExpectedResultInference.kt");
    common::expect_box_same_as_kotlinc(source, "variant_expected_result_both_bounds");
}

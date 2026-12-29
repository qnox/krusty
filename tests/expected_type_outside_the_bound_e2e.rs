//! An expected type outside a return-only type parameter's bound still infers the call, as the
//! intersection of the two.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/ExpectedTypeOutsideTheBound.kt");
const STEM: &str = "ExpectedTypeOutsideTheBound";

#[test]
fn an_expected_type_outside_the_bound_infers_an_intersection() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    common::assert_classes_identical_to_kotlinc(
        STEM,
        PROGRAM,
        &["ExpectedTypeOutsideTheBoundKt", "Owner"],
    );
}

/// An invariant occurrence fixes the variable to the expected argument, which the bound rejects.
#[test]
fn an_invariant_expected_argument_outside_the_bound_is_not_inferred() {
    let source = "interface View<V>\nfun <V : CharSequence> make(): View<V> = TODO()\nval x: View<Int> = make()\n";
    assert_eq!(
        common::front_end_diagnostics_with_stdlib(source),
        ["initializer type mismatch: expected 'View<Int>', actual 'View<V>'."]
    );
}

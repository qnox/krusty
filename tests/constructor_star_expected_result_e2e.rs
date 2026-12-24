use super::common;

/// An expected constructor application with a star-projected slot (`Req<*, String>`) fixes the
/// other slots and leaves the starred one to the arguments, as kotlinc infers it.
#[test]
fn a_star_projected_expected_type_still_fixes_the_constructor_result() {
    let source = include_str!("box_regressions/constructorStarProjectedExpectedResult.kt");
    common::expect_box_same_as_kotlinc(source, "constructor_star_expected_result");
}

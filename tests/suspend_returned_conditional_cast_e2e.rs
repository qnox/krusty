//! A suspend function returns its result as an erased `Object`, yet a returned conditional's
//! branches are cast to the declared type. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/suspendReturnedConditionalCastsBranchesToDeclaredType.kt");

#[test]
fn a_suspend_returned_conditional_casts_each_branch_to_the_declared_type() {
    common::assert_classes_identical_to_kotlinc(
        "SuspendReturnedConditionalCast",
        SOURCE,
        &[
            "Planner",
            "Planner$observe$1",
            "Planner$whenForm$1",
            "Planner$expressionBody$1",
        ],
    );
}

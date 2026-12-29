//! kotlinc joins a `when` arm's conditions at the first condition's start offset, so the `||`
//! over three or more of them marks that line. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/whenArmWithThreeConditionsLines.kt");

#[test]
fn an_arm_with_three_conditions_marks_the_first_conditions_line() {
    common::assert_classes_identical_to_kotlinc(
        "WhenArmConditionsLine",
        SOURCE,
        &["WhenArmConditionsLineKt"],
    );
}

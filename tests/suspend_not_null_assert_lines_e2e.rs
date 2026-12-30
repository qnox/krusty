//! A source `!!` over a suspension result checks a duplicate of the value, also where the
//! suspending call and the value before it stand on different lines.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/notNullAssertAfterSuspensionOnAnotherLine.kt");

#[test]
fn a_not_null_assert_on_another_line_follows_a_suspension_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "NotNullAssertAfterSuspension",
        SOURCE,
        &["Source", "NotNullAssertAfterSuspensionKt"],
    );
}

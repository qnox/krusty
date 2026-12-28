//! kotlinc marks the implicit not-null check of a returned Java value at the line of the last
//! smart-cast read inside it. A check on another line than the call keeps its temporary, and one
//! on the same line folds into a `dup`. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/platformCheckAfterSmartCastArgumentLine.kt");

#[test]
fn a_check_on_a_smart_cast_argument_line_keeps_its_temporary() {
    common::assert_classes_identical_to_kotlinc(
        "PlatformCheckSmartCastLine",
        SOURCE,
        &["PlatformCheckSmartCastLineKt", "User", "Profile"],
    );
}

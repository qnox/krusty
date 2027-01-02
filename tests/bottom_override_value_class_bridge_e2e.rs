//! A `Nothing?` override of a member that takes and returns a value class, against kotlinc.
//!
//! The bridge satisfying the supertype member has no value class to box on the way out of the
//! override, but its arguments still cross to the override's carriers. krusty cast them to the box
//! and named a target that does not exist.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/BottomOverrideOfValueClassMember.kt");

#[test]
fn a_bottom_override_bridge_passes_carriers_as_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "BottomOverrideValueClassBridge",
        &common::portable_sources::for_jvm(PROGRAM),
        &["O"],
    );
}

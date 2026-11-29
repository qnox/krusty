//! `java.lang.Object.getClass()` is not a member of any Kotlin type, so a `getClass()` extension
//! on the receiver is the call kotlinc selects (`IrType.getClass()` in the Kotlin compiler's own
//! sources).

use super::common;

const EXTENSION_WINS: &str =
    include_str!("box_regressions/objectGetClassHiddenFromKotlinReceivers.kt");

#[test]
fn a_get_class_extension_wins_over_the_object_method() {
    common::expect_box_same_as_kotlinc(EXTENSION_WINS, "ObjectGetClassHidden");
}

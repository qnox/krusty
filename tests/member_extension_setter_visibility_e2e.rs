//! A member-extension property's setter records its own visibility in class metadata.
//!
//! kotlinc writes `private set` / `protected set` into `Property.setter_flags` of a member
//! extension as it does for a member property. krusty recorded the property's visibility.

use super::common;

const SOURCE: &str = include_str!("box_regressions/memberExtensionPrivateSetter.kt");

#[test]
fn member_extension_setter_visibility_is_recorded_as_kotlinc_does() {
    common::assert_class_matches_kotlinc("MemberExtensionPrivateSetter", SOURCE, "Test");
    common::expect_box_same_as_kotlinc(SOURCE, "MemberExtensionPrivateSetterRun");
}

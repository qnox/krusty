//! A member called on `this` inside its own generic class keeps the class's type parameter fixed,
//! so a SAM constructor argument for an `in T` parameter is the application the parameter expects
//! and the class matches kotlinc byte for byte. The program is the shared portable regression,
//! whole.

use super::common;

#[test]
fn member_call_on_this_keeps_the_class_type_parameter_and_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "MemberCallOnThis",
        include_str!("box_regressions/memberCallOnThisKeepsClassTypeParameter.kt"),
        &["MemberCallOnThisKt", "Sorter", "Bounded"],
    );
}

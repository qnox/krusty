//! A SAM constructor argument whose lambda waits for the enclosing generic call keeps the
//! interface's type argument open for that call, so the lambda parameter takes the receiver's
//! element type and the classes match kotlinc byte for byte. The program is the shared portable
//! regression, whole.

use super::common;

#[test]
fn sam_constructor_argument_of_a_generic_call_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "SamConstructorArgumentOfGenericCall",
        include_str!("box_regressions/samConstructorArgumentOfGenericCall.kt"),
        &["SamConstructorArgumentOfGenericCallKt", "Check"],
    );
}

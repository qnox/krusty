//! `apply` and `also` on a value class return the saved receiver as kotlinc does, with no padding
//! `nop` before the value. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassScopeFunctionResult.kt");

#[test]
fn a_scope_function_on_a_value_class_returns_its_receiver_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassScopeFunctionResult",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassScopeFunctionResultKt", "Count", "Label"],
    );
}

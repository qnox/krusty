//! A value class written into a static declared as a supertype is boxed. Classes are compared byte
//! for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassStoredInSupertypeStatic.kt");

#[test]
fn a_supertype_static_holds_the_boxed_value_class_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassSupertypeStatic",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassSupertypeStaticKt",
            "Holder",
            "Holder$Companion",
            "Chosen",
            "Single",
            "Plain",
            "Guarded",
        ],
    );
}

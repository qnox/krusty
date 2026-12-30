//! `also` on a value class in a property initializer, an `init` block, constructors,
//! objects and top-level properties. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassAlsoInInitializer.kt");

#[test]
fn an_also_in_an_initializer_keeps_its_receivers_form_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassAlsoInInitializer",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassAlsoInInitializerKt",
            "Count",
            "Property",
            "Block",
            "Single",
            "Holder",
            "Holder$Companion",
            "Base",
            "Delegating",
            "Secondary",
        ],
    );
}

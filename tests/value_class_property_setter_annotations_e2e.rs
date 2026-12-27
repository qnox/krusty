//! A value class's computed `var` is a static `-impl` pair over the carrier. The setter's value
//! parameter keeps the nullability the property declares; the carrier in front of it does not
//! stand in for it.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/valueClassWritableComputedProperty.kt");

#[test]
fn value_class_property_setters_annotate_their_declared_parameter_like_kotlinc() {
    let source = PROGRAM.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::assert_classes_identical_to_kotlinc(
        "valueClassWritableComputedProperty",
        &source,
        &["Wrap"],
    );
}

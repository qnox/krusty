//! A constructor taking a value class records its `DefaultConstructorMarker` accessor in
//! `@Metadata`, except where callers never name it: a private constructor and a sealed class's
//! record the erased `<init>`.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/hiddenValueClassConstructorSignatures.kt");

#[test]
fn hidden_value_class_constructors_record_the_erased_signature_like_kotlinc() {
    let source = PROGRAM.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::assert_classes_identical_to_kotlinc(
        "hiddenValueClassConstructorSignatures",
        &source,
        &["Primary", "Secondary", "Hidden"],
    );
}

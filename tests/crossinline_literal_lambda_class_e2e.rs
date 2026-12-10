//! A lambda written in a `crossinline` literal's body is a class (`blocks$1$1`), not an
//! `invokedynamic`: the literal moves into the object the callee regenerates, which reaches the class
//! and not a caller's private method (which failed with `NoSuchMethodError`).

use super::common;


const SOURCE: &str = include_str!("box_regressions/crossinlineLiteralLambdaIsClass.kt");

#[test]
fn a_lambda_in_a_crossinline_literal_is_a_class_as_in_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "CrossinlineLiteralLambdaIsClass",
        SOURCE,
        &[
            "CrossinlineLiteralLambdaIsClassKt",
            "CrossinlineLiteralLambdaIsClassKt$blocks$$inlined$mapNotNull$1",
            "CrossinlineLiteralLambdaIsClassKt$blocks$$inlined$mapNotNull$1$1",
            "CrossinlineLiteralLambdaIsClassKt$blocks$1$1",
            "CrossinlineLiteralLambdaIsClassKt$mapNotNull$$inlined$source$1",
            "CrossinlineLiteralLambdaIsClassKt$mapNotNull$1$1",
            "CrossinlineLiteralLambdaIsClassKt$source$1",
            "CrossinlineLiteralLambdaIsClassKt$sourceOf$$inlined$source$1",
            "CrossinlineLiteralLambdaIsClassKt$toList$1",
        ],
    );
}

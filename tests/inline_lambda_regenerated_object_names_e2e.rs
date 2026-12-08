//! A regenerated object named inside an inlined lambda's body.
//!
//! kotlinc numbers the copies an inline call makes under the function that holds the call. When
//! the call is written in the body of a lambda passed to an inline function, that function is the
//! lambda (`box$lambda$0`), though the copy is still enclosed by the method the body was inlined
//! into.

use super::common;

const SOURCE: &str = include_str!("box_regressions/inlineLambdaRegeneratedObjectNames.kt");

#[test]
fn a_regenerated_object_in_an_inlined_lambda_is_named_after_the_lambda() {
    common::assert_classes_identical_to_kotlinc(
        "InlineLambdaRegeneratedObjectNames",
        SOURCE,
        &[
            "InlineLambdaRegeneratedObjectNamesKt",
            "InlineLambdaRegeneratedObjectNamesKt$direct$$inlined$capture$1",
            "InlineLambdaRegeneratedObjectNamesKt$inLambda$lambda$0$$inlined$capture$1",
            "InlineLambdaRegeneratedObjectNamesKt$inNestedLambda$lambda$0$0$$inlined$capture$1",
            "InlineLambdaRegeneratedObjectNamesKt$box$$inlined$capture$1",
        ],
    );
}

const OPERAND_SOURCE: &str = include_str!("box_regressions/inlineLambdaOperandObjectNames.kt");

/// The receiver of the inline call is evaluated before its lambda's body begins, so a copy made
/// there is not named after the lambda.
#[test]
fn a_regenerated_object_in_an_inline_call_operand_is_not_named_after_the_lambda() {
    common::assert_classes_identical_to_kotlinc(
        "InlineLambdaOperandObjectNames",
        OPERAND_SOURCE,
        &[
            "InlineLambdaOperandObjectNamesKt",
            "InlineLambdaOperandObjectNamesKt$box$$inlined$make$1",
            "Named",
        ],
    );
}

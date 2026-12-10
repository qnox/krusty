//! A call that passes a lambda after a vararg's elements infers the declared result's type
//! argument, so a property initialized by it is `Adapter<Int>` as kotlinc writes it.
use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/varargTrailingLambdaResultKeepsTypeArgument.kt");

#[test]
fn a_lambda_after_vararg_elements_keeps_the_result_type_argument() {
    common::expect_box_ok_with_stdlib(PROGRAM, "VarargTrailingLambdaResultKeepsTypeArgument");
}

#[test]
fn the_property_types_inferred_from_such_calls_are_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "VarargTrailingLambdaResultKeepsTypeArgument",
        PROGRAM,
        &["Adapter", "VarargTrailingLambdaResultKeepsTypeArgumentKt"],
    );
}

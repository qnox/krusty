//! A lambda written as the value of a conditional argument (`if`, `when`, `try`, `?:`) takes its
//! receiver and parameters from the parameter the argument reaches, for every kind of call.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/conditionalLambdaArguments.kt");

#[test]
fn a_conditional_lambda_argument_is_shaped_by_its_parameter() {
    common::expect_box_same_as_kotlinc(PROGRAM, "conditional_lambda_argument");
}

#[test]
fn conditional_lambda_argument_classes_match_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ConditionalLambdaArguments",
        PROGRAM,
        &[
            "Box",
            "Member",
            "Base",
            "Derived",
            "Holder",
            "Held",
            "ConditionalLambdaArgumentsKt",
        ],
    );
}

//! A lambda's class implements `FunctionN` of the expected function type, not of the type its
//! body happens to have, for a concrete and an enclosing type-parameter result.

use super::common;

#[test]
fn a_lambda_implements_its_expected_return_type() {
    let classes = common::classes_against_kotlinc_module(&[(
        "lambdaResultTakesExpectedFunctionResult.kt",
        include_str!("box_regressions/lambdaResultTakesExpectedFunctionResult.kt"),
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

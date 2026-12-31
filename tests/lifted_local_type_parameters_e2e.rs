//! The type parameters of a lifted local function are those it captures from outside it, never one
//! a local class inside it declares.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/liftedLocalFunctionInnerTypeParameter.kt");

#[test]
fn an_inner_class_type_parameter_is_not_captured_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "LiftedInnerTypeParameter",
        PROGRAM,
        &["LiftedInnerTypeParameterKt"],
    );
}

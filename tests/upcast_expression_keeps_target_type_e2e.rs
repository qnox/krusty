use super::common;

const PROGRAM: &str = include_str!("box_regressions/upcastExpressionKeepsTargetType.kt");

/// A cast expression has its target type: overload selection, the argument it passes and the
/// receiver of a member call read `(value as Base)` as `Base`, never as the smart-cast or declared
/// type of `value`.
#[test]
fn an_upcast_expression_is_its_target_type() {
    common::expect_box_same_as_kotlinc(PROGRAM, "upcast_expression_keeps_target_type");
    common::expect_native_box(PROGRAM, "upcast_expression_keeps_target_type", "OK");
}

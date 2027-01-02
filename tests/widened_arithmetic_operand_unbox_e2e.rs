//! An arithmetic operand held as a reference is unboxed straight to the operator's type
//! (`Number.longValue` for an `Int` in a `Long` sum); a comparison unboxes it at its own type first.
use super::common;

const SOURCE: &str = include_str!("box_regressions/widenedArithmeticOperandUnboxesOnce.kt");

#[test]
fn a_widened_arithmetic_operand_is_unboxed_once() {
    common::assert_class_code_matches_kotlinc(
        "widenedArithmeticOperandUnboxesOnce",
        SOURCE,
        "WidenedArithmeticOperandUnboxesOnceKt",
    );
}

//! A conversion realizing an inlined getter (`Char.code`) over an inlined receiver states its line
//! after the receiver, on a `nop` that survives only ahead of another line.
use super::common;

const SOURCE: &str = include_str!("box_regressions/inPlaceConversionLineAfterInlinedOperand.kt");

#[test]
fn a_conversion_over_an_inlined_receiver_states_its_line_after_it() {
    common::assert_class_code_matches_kotlinc(
        "inPlaceConversionLineAfterInlinedOperand",
        SOURCE,
        "InPlaceConversionLineAfterInlinedOperandKt",
    );
}

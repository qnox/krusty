//! A function value converted for an inline function's parameter is invoked in place, as kotlinc
//! inlines the conversion's adapter: the call declares no adapter class.

use super::common;

const SOURCE: &str = include_str!("box_regressions/convertedValueInlineArgument.kt");

#[test]
fn a_converted_value_passed_to_an_inline_function_declares_kotlincs_classes() {
    let classes = common::classes_against_kotlinc_module(&[("Converted.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn the_converted_values_run_like_kotlinc() {
    common::expect_box_same_as_kotlinc(SOURCE, "Converted");
}

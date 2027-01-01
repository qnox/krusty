//! A suspend conversion of a function value at a functional interface compiles to kotlinc's one
//! class per conversion, which implements the interface and `FunctionAdapter` over the converted
//! value. Each class is compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/suspendConversionSamClasses.kt");

#[test]
fn a_converted_function_value_implements_the_interface_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Sam.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn the_converted_values_run_like_kotlinc() {
    common::expect_box_same_as_kotlinc(SOURCE, "Sam");
}

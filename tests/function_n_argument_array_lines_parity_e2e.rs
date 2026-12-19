//! Bytecode parity against kotlinc for `LineNumberTable` entries around packed argument
//! arrays in high-arity `FunctionN.invoke` calls.

use super::common;

#[test]
fn function_n_argument_array_lines_match_kotlinc_bytes() {
    let source = include_str!("box_regressions/functionNArgumentArrayLines.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("FunctionNArgumentArrayLines.kt", source)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "FunctionNArgumentArrayLinesKt");
}

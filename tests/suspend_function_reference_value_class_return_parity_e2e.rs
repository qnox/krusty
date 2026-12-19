//! Bytecode parity against kotlinc for a suspend function reference returning a value class
//! wrapped in `box-impl` / `unbox-impl`.

use super::common;

#[test]
fn suspend_function_reference_value_class_return_matches_kotlinc_bytes() {
    let source = include_str!("box_regressions/suspendFunctionReferenceValueClassReturn.kt");
    let differences = common::classes_against_kotlinc_module(&[(
        "SuspendFunctionReferenceValueClassReturn.kt",
        source,
    )])
    .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "SuspendFunctionReferenceValueClassReturnKt");
}

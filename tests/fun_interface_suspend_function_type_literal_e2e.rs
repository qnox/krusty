//! A lambda converted to a fun interface extending a suspend function type is the interface's
//! implementation class, as in kotlinc: a singleton with the specialized suspend method and the
//! erased `FunctionN.invoke` bridge. kotlinc's class shape is the oracle.

use super::common;

const SOURCE: &str = include_str!("box_regressions/FunInterfaceSuspendFunctionTypeLiteral.kt");

#[test]
fn a_suspend_function_type_fun_interface_literal_runs() {
    common::expect_box_ok_with_stdlib(SOURCE, "FunInterfaceSuspendFunctionTypeLiteralRun");
}

#[test]
fn a_suspend_function_type_fun_interface_literal_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceSuspendFunctionTypeLiteral",
        SOURCE,
        &[
            "FunInterfaceSuspendFunctionTypeLiteralKt",
            "FunInterfaceSuspendFunctionTypeLiteralKt$box$s$1",
        ],
    );
}

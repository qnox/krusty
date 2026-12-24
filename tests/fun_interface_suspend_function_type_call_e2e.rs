//! A fun interface extending a suspend function type is invoked as the suspend function value it
//! is: `doubling(5)` is the erased `FunctionN.invoke` taking the continuation as an `Object`, as
//! kotlinc emits it, with no upcast. kotlinc's class shape is the oracle.

use super::common;

const SOURCE: &str = include_str!("box_regressions/FunInterfaceSuspendFunctionTypeCall.kt");

#[test]
fn a_suspend_function_type_fun_interface_is_called_directly() {
    common::expect_box_ok_with_stdlib(SOURCE, "SuspendFunctionTypeFunInterfaceCall");
}

#[test]
fn a_direct_call_of_a_suspend_function_type_fun_interface_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceSuspendFunctionTypeCall",
        SOURCE,
        &[
            "FunInterfaceSuspendFunctionTypeCallKt",
            "FunInterfaceSuspendFunctionTypeCallKt$box$body$1",
            "FunInterfaceSuspendFunctionTypeCallKt$sam$Suspending$0",
        ],
    );
}

//! A fun interface extending a function type is converted from a lambda as an indy lambda and from
//! a function value as a `$sam$` wrapper whose method wears the interface's own shape, with the
//! erased `FunctionN.invoke` reaching it by a bridge. kotlinc's class shape is the oracle.

use super::common;

const SOURCE: &str = include_str!("box_regressions/FunInterfaceExtendingFunctionType.kt");

#[test]
fn a_fun_interface_extending_a_function_type_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceExtendingFunctionType",
        SOURCE,
        &[
            "FunInterfaceExtendingFunctionTypeKt",
            "FunInterfaceExtendingFunctionTypeKt$sam$IntMapper$0",
            "FunInterfaceExtendingFunctionTypeKt$sam$Mapper$0",
            "FunInterfaceExtendingFunctionTypeKt$sam$Child$0",
            "FunInterfaceExtendingFunctionTypeKt$sam$Suspending$0",
        ],
    );
}

#[test]
fn a_fun_interface_extending_a_function_type_runs_through_its_erased_invoke() {
    common::expect_box_ok_with_stdlib(SOURCE, "FunInterfaceExtendingFunctionTypeRun");
}

/// PLATFORM-SPECIFIC: a suspend function value is its physical function taking the continuation
/// only on the JVM, so reading one back as `(Int, Continuation<Int>) -> Any?` is JVM-only.
const PHYSICAL_SOURCE: &str = r#"
import kotlin.coroutines.*

fun interface Suspending : suspend (Int) -> Int

fun wrapSuspending(f: suspend (Int) -> Int) = Suspending(f)

fun box(): String {
    val suspendDoubling = { x: Int, _: Continuation<Int> -> x * 2 } as Any as suspend (Int) -> Int
    val doubling = wrapSuspending(suspendDoubling)
    @Suppress("UNCHECKED_CAST")
    val physical = doubling as Any as (Int, Continuation<Int>) -> Any?
    val viaPhysical = physical(5, Continuation(EmptyCoroutineContext) {})
    if (viaPhysical != 10) return "Suspending: $viaPhysical"
    return "OK"
}"#;

#[test]
fn a_suspending_fun_interface_is_its_physical_function_on_the_jvm() {
    common::expect_box_ok_with_stdlib(PHYSICAL_SOURCE, "FunInterfaceSuspendingPhysical");
}

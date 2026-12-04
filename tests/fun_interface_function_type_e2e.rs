//! A fun interface extending a function type is converted from a lambda as an indy lambda and from
//! a function value as a `$sam$` wrapper whose method wears the interface's own shape, with the
//! erased `FunctionN.invoke` reaching it by a bridge. kotlinc's class shape is the oracle.
//!
//! PLATFORM-SPECIFIC: the Native and Wasm lanes do not yet realize a fun interface extending a
//! function type, so the program is pinned here on the JVM until they do; it then moves to
//! `tests/box_regressions/` and runs on every lane.

use super::common;

const SOURCE: &str = r#"package main
// A fun interface extending a function type is implemented by a class whose method wears the
// interface's own shape and whose erased `FunctionN.invoke` reaches it by a bridge.
import kotlin.coroutines.*

fun interface IntMapper : (Int) -> Int

fun interface Mapper<T> : (T) -> T

interface Parent<T> {
    fun apply(x: T): T
}

fun interface Child : Parent<Int>

fun interface Suspending : suspend (Int) -> Int

fun wrap(f: (Int) -> Int) = IntMapper(f)

fun <T> wrapGeneric(f: (T) -> T) = Mapper<T>(f)

fun wrapChild(f: (Int) -> Int) = Child(f)

fun wrapSuspending(f: suspend (Int) -> Int) = Suspending(f)

fun box(): String {
    val mapper = wrap { it * 2 }
    if (mapper(3) != 6) return "IntMapper: ${mapper(3)}"
    @Suppress("UNCHECKED_CAST")
    val erased = mapper as Any as (Any?) -> Any?
    if (erased(4) != 8) return "erased IntMapper: ${erased(4)}"

    val literal = IntMapper { it + 1 }
    if (literal(1) != 2 || (literal as Any as (Any?) -> Any?)(1) != 2) return "literal"

    val generic = wrapGeneric<String> { it + "!" }
    if (generic("a") != "a!") return "Mapper: ${generic("a")}"

    val child = wrapChild { it + 10 }
    if (child.apply(1) != 11) return "Child: ${child.apply(1)}"
    val parent: Parent<Int> = child
    if (parent.apply(2) != 12) return "Child as Parent: ${parent.apply(2)}"

    // A suspend function value is its physical function taking the continuation, so a plain lambda of
    // that shape stands in for one without a suspend lambda class of its own.
    val suspendDoubling = { x: Int, _: Continuation<Int> -> x * 2 } as Any as suspend (Int) -> Int
    val doubling = wrapSuspending(suspendDoubling)
    @Suppress("UNCHECKED_CAST")
    val physical = doubling as Any as (Int, Continuation<Int>) -> Any?
    val viaPhysical = physical(5, Continuation(EmptyCoroutineContext) {})
    if (viaPhysical != 10) return "Suspending: $viaPhysical"
    return "OK"
}"#;

#[test]
fn a_fun_interface_extending_a_function_type_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceExtendingFunctionType",
        SOURCE,
        &[
            "main/FunInterfaceExtendingFunctionTypeKt",
            "main/FunInterfaceExtendingFunctionTypeKt$sam$main_IntMapper$0",
            "main/FunInterfaceExtendingFunctionTypeKt$sam$main_Mapper$0",
            "main/FunInterfaceExtendingFunctionTypeKt$sam$main_Child$0",
            "main/FunInterfaceExtendingFunctionTypeKt$sam$main_Suspending$0",
        ],
    );
}

#[test]
fn a_fun_interface_extending_a_function_type_runs_through_its_erased_invoke() {
    common::expect_box_ok_with_stdlib(SOURCE, "FunInterfaceExtendingFunctionTypeRun");
}

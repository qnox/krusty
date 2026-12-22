//! A `null` literal passed to a Java platform parameter whose substituted type is a FUNCTION
//! classifier. `AtomicReference<F>.getAndSet(F)` declares a platform `F!` parameter; with
//! `F := (String) -> String` the argument position is `Function1<String, String>!`, and Java's
//! flexible nullability admits `null`. Normalizing the nominal `FunctionN` classifier onto its
//! callable shape must keep the platform wrapper — collapsing `T!` to non-null rejects the literal.

use super::common;

/// A non-null function parameter rejects `null`. The diagnostic list, including file, line, column,
/// message, and order, must match kotlinc.
#[test]
fn null_to_a_non_null_function_parameter_is_rejected() {
    let result = common::compiler_diagnostics(
        &[(
            "Main.kt",
            r#"
fun take(f: (String) -> String): String = f("x")

fun box(): String = take(null)
"#,
        )],
        &[],
    );
    common::expect_identical_rejection(&result, "null passed to a non-null function parameter");
}

/// Passing a lambda whose body returns the wrong type to a nullable generic constructor slot
/// must bind the lambda parameter (`s: String`) and enforce the fixed return type (`Int`), matching
/// kotlinc's `RETURN_TYPE_MISMATCH`.
#[test]
fn nullable_generic_constructor_lambda_return_mismatch_matches_kotlinc() {
    let result = common::compiler_diagnostics(
        &[(
            "Main.kt",
            r#"
class Box<T>(val v: T?)

fun f() {
    Box<(String) -> Int>({ s -> s })
}
"#,
        )],
        &[],
    );
    common::expect_identical_rejection(
        &result,
        "return mismatch in lambda passed to nullable generic constructor",
    );
}

/// Passing a lambda whose body returns the wrong type to a Java platform-nullable constructor slot
/// (`AtomicReference<V>` where `V!` instantiates to `((Int) -> Int)!`) must bind `x: Int` and
/// enforce the fixed return type (`Int`), matching kotlinc identically.
#[test]
fn platform_generic_constructor_lambda_return_mismatch_matches_kotlinc() {
    let result = common::compiler_diagnostics(
        &[(
            "Main.kt",
            r#"
import java.util.concurrent.atomic.AtomicReference

fun f() {
    AtomicReference<(Int) -> Int>({ x -> "wrong" })
}
"#,
        )],
        &[],
    );
    common::expect_identical_rejection(
        &result,
        "return mismatch in lambda passed to Java platform generic constructor",
    );
}

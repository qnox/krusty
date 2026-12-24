//! `mapNotNullTo(this)` inside `buildSet` is accepted by kotlinc.
//!
//! The program lives once in the shared box inventory. This comparison reads that source and
//! checks both compilers' complete diagnostics, including anything either prints on stdout:
//! the same file, line, column, message and order, and the same count. Acceptance is the empty
//! list from both.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/mapNotNullToBuildSetReceiver.kt");

#[test]
fn map_not_null_to_build_set_receiver_matches_kotlinc() {
    let result = common::compiler_diagnostics(
        &[("mapNotNullToBuildSetReceiver.kt", PROGRAM)],
        &[common::stdlib_jar()],
    );
    let krusty = complete_diagnostics(&result.krusty_stdout, &result.krusty_stderr);
    let kotlinc = complete_diagnostics("", &result.reference_stderr);
    assert_eq!(
        (result.krusty_code, krusty.len(), krusty),
        (result.reference_code, kotlinc.len(), kotlinc),
        "krusty stdout:\n{}\nkrusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
    common::expect_box_ok_with_stdlib(PROGRAM, "mapNotNullToBuildSetReceiver");
}

/// `MutableSet<String>` cannot satisfy `C : Number`. The builder element is fixed, so the
/// mismatch is a classifier failure and both compilers reject the candidate.
const OPEN_BUILDER_NUMBER_BOUND: &str = r#"fun <C : Number> onlyNumber(value: C): C = value

fun reject() {
    buildSet<String> {
        onlyNumber(this)
    }
}
"#;

/// `add("a")` infers the builder element. `onlyNumber(this)` still cannot meet `C : Number`,
/// and both compilers report that mismatch against the open builder variable.
const INFERRED_BUILDER_NUMBER_BOUND: &str = r#"fun <C : Number> onlyNumber(value: C): C = value

fun reject() {
    buildSet {
        add("a")
        onlyNumber(this)
    }
}
"#;

#[test]
fn inferred_builder_number_bound_matches_kotlinc() {
    let result = common::compiler_diagnostics(
        &[("inferOpenBuilderBound.kt", INFERRED_BUILDER_NUMBER_BOUND)],
        &[common::stdlib_jar()],
    );
    let krusty = complete_diagnostics(&result.krusty_stdout, &result.krusty_stderr);
    let kotlinc = complete_diagnostics("", &result.reference_stderr);
    assert_eq!(
        (result.krusty_code, krusty.len(), krusty),
        (result.reference_code, kotlinc.len(), kotlinc),
        "krusty stdout:\n{}\nkrusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
}

#[test]
fn open_builder_number_bound_matches_kotlinc() {
    let result = common::compiler_diagnostics(
        &[("rejectOpenBuilderBound.kt", OPEN_BUILDER_NUMBER_BOUND)],
        &[common::stdlib_jar()],
    );
    let krusty = complete_diagnostics(&result.krusty_stdout, &result.krusty_stderr);
    let kotlinc = complete_diagnostics("", &result.reference_stderr);
    assert_eq!(
        (result.krusty_code, krusty.len(), krusty),
        (result.reference_code, kotlinc.len(), kotlinc),
        "krusty stdout:\n{}\nkrusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
}

#[test]
fn nested_continuation_lambda_inherits_outer_type_parameter_without_leaving_inference_variables() {
    let source = "\
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun produce(value: String): String = value

fun <T> runSuspend(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String = runSuspend { produce(\"OK\") }
";
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ContinuationLambda.kt", source)],
        &[common::stdlib_jar()],
        &[],
    );
    let krusty = complete_diagnostics(&result.krusty_stdout, &result.krusty_stderr);
    let kotlinc = complete_diagnostics("", &result.reference_stderr);
    assert_eq!(
        (result.krusty_code, krusty.len(), krusty),
        (result.reference_code, kotlinc.len(), kotlinc),
        "krusty stdout:\n{}\nkrusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
    common::expect_box_ok_with_stdlib(source, "ContinuationLambdaKt");
}

/// Errors from both streams, in emission order: stderr first, then any error a compiler wrote
/// to stdout. A successful compile's `ok:` line contributes nothing.
fn complete_diagnostics(stdout: &str, stderr: &str) -> Vec<common::CompilerError> {
    let mut diagnostics = common::compiler_errors(stderr);
    diagnostics.extend(common::compiler_errors(stdout));
    diagnostics
}

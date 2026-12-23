//! A private suspend inline callee that only invokes its `crossinline` suspend parameter is
//! inlined from its compiled body, as kotlinc does: the literal replaces the invoke, and the
//! caller's one state machine runs the callee's body and the literal's suspensions, so the caller
//! gets a continuation class of its own.

use super::common;

const PROGRAM: &str = r#"import kotlin.coroutines.*

private suspend inline fun <R> one(s: String, crossinline f: suspend (String) -> R): R = f(s + "x")

private suspend inline fun <R> two(s: String, crossinline f: suspend (String, Int) -> R): R = f(s, s.length)

private suspend inline fun <R> none(crossinline f: suspend () -> R): R = f()

suspend fun echo(s: String): String = s

suspend fun suspending(s: String, t: String): String = one(s) { echo(it + t) + t }

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = { result = suspending("d", "e") }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "dxee") "OK" else "FAIL: " + result
}
"#;

#[test]
fn the_program_runs() {
    assert_eq!(
        common::expect_box_run_with_stdlib(PROGRAM, "CompiledSuspendCallee"),
        "OK"
    );
}

#[test]
fn the_callers_classes_are_kotlincs() {
    let classes = common::classes_against_kotlinc_module(&[("Program.kt", PROGRAM)]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &classes.reference {
        assert!(
            classes.krusty.get(name) == Some(bytes),
            "{name} differs from kotlinc's bytes"
        );
    }
}

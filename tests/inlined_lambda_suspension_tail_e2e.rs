//! A suspend function that returns a private suspend inline function's call, whose lambda ends in
//! a suspension, stays a tail call as kotlinc compiles it: the lambda's `Object` result is
//! returned without a cast.

use super::common;

#[test]
fn a_private_suspend_inline_call_returning_a_lambda_suspension_is_a_tail_call() {
    const SRC: &str = r#"interface Status {
    suspend fun status(name: String): String?
}

class Gateway(private val inner: Status) {
    suspend fun read(name: String): String? = wrapped(name) { inner.status(it) }

    private suspend inline fun <R> wrapped(name: String, block: suspend (String) -> R): R = block(name)
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("Gateway.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

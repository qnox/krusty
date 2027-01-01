//! The compiled body of a `suspend inline` function is built by the coroutine transformer, so the
//! unit a nested inline call returns keeps the closing `nop` kotlinc writes for it, even though
//! the unit has no line of its own beyond the call's.

use super::bytecode_comparison_support::{compare_with_kotlinc_plugin_jdk, method_instructions};

/// `withHead` is an inline callee whose lambda suspends: the compiled `read` keeps kotlinc's `nop`
/// where the inlined call ends, ahead of the value `read` returns.
#[test]
fn a_nested_inline_call_that_suspends_keeps_its_closing_nop_in_a_suspend_inline_body() {
    let src = "class Source { suspend fun fill(): Int = 3 }\n\
               inline fun withHead(size: Int, block: (Int) -> Unit) = block(size)\n\
               suspend inline fun Source.read(): Int {\n\
               \x20   var result = 0\n\
               \x20   withHead(1) { result = fill() }\n\
               \x20   return result\n\
               }\n";
    let comparison = compare_with_kotlinc_plugin_jdk(
        "SuspendInlineClosingNop",
        src,
        "SuspendInlineClosingNopKt",
        "1.8",
        &[],
    )
    .expect("reference kotlinc unavailable under the test harness");
    let marker = "java.lang.Object read(Source, kotlin.coroutines.Continuation";
    let expected = method_instructions(&comparison.reference, marker);
    assert!(
        expected.iter().any(|row| row.ends_with(": nop")),
        "the reference body has no nop to compare: {expected:#?}"
    );
    assert_eq!(method_instructions(&comparison.krusty, marker), expected);
}

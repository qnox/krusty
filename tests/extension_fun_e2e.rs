//! Top-level extension functions `fun Recv.name(…)` — compiled as static methods whose first
//! parameter is the receiver (Kotlin's strategy). Same-named extensions on different receivers don't
//! collide (dispatched by receiver). A user `operator fun` extension overrides the builtin operator.
//! Round-tripped under `-Xverify:all`.

use super::common;

/// A parenthesized extension callee is evaluated before its receiver.
/// Official box `extensionFunctions/executionOrder.kt`.
#[test]
fn parenthesized_extension_callee_runs_before_the_receiver() {
    let src = "var result = \"\"\n\
fun getReceiver(): Int {\n\
result += \"getReceiver->\"\n\
return 1\n\
}\n\
fun getFun(b: Int.(Int) -> Unit): Int.(Int) -> Unit {\n\
result += \"getFun()->\"\n\
return b\n\
}\n\
fun box(): String {\n\
getReceiver().(getFun({ result += \"End\" }))(1)\n\
return if (result == \"getFun()->getReceiver->End\") \"OK\" else result\n\
}\n";
    common::expect_box_ok_with_stdlib(src, "executionOrder");
}

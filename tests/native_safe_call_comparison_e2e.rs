//! A safe call that yields null leaves the other side of `==` unevaluated, a suspending one too.
//!
//! PLATFORM-SPECIFIC: kotlinc on the JVM skips the other operand, while kotlinc-native and
//! kotlinc-wasm evaluate it once the comparison suspends, so those targets' oracles cannot state
//! this program. The expectation is the JVM's, which krusty keeps on Native.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const SOURCE: &str = r#"import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var log = ""

suspend fun awaited(): Int {
    log += "awaited;"
    return suspendCoroutineUninterceptedOrReturn { continuation ->
        continuation.resume(3)
        COROUTINE_SUSPENDED
    }
}

suspend fun compared(s: String?): Boolean = s?.length == awaited()

suspend fun chosen(s: String?): String {
    val z = if (s?.length != awaited()) "ne" else "eq"
    return z
}

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = ""
    builder {
        result += "${compared(null)};${chosen(null)};"
        result += "${compared("abc")};${chosen("abc")}"
    }
    if (result != "false;ne;true;eq") return "FAIL: $result"
    return if (log == "awaited;awaited;") "OK" else "FAIL: $log"
}
"#;

#[test]
fn a_null_safe_call_skips_a_suspending_operand() {
    expect_box_ok_with_stdlib(SOURCE, "SafeCallComparisonSkipsSuspendOperand");
    expect_native_box(SOURCE, "SafeCallComparisonSkipsSuspendOperand", "OK");
}

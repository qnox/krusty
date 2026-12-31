//! A suspend function that returns a private suspend inline function's call, whose lambda ends in
//! a suspension, stays a tail call as kotlinc compiles it: the lambda's `Object` result is
//! returned without a cast or primitive unboxing/boxing round trip.

use super::common;

#[test]
fn a_private_suspend_inline_call_returning_a_lambda_suspension_is_a_tail_call() {
    const SRC: &str = r#"import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface Status {
    suspend fun status(name: String): String?
    suspend fun num(x: Int): Int
}

class Gateway(private val inner: Status) {
    suspend fun read(name: String): String? = wrapped(name) { inner.status(it) }

    suspend fun count(n: Int): Int = wrappedInt(n) { inner.num(it) }

    suspend fun countPlus(n: Int): Int = wrappedInt(n) { inner.num(it) } + 1

    suspend fun countThenRead(n: Int, name: String): String? = wrapped(name) {
        inner.num(n)
        inner.status(it)
    }

    private suspend inline fun <R> wrapped(name: String, block: suspend (String) -> R): R = block(name)

    private suspend inline fun <R> wrappedInt(x: Int, block: suspend (Int) -> R): R = block(x)
}

fun <T> runSuspend(block: suspend () -> T): T {
    var result: T? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result as T
}

fun box(): String {
    val status = object : Status {
        override suspend fun status(name: String): String? = if (name == "ok") "up" else null
        override suspend fun num(x: Int): Int = x * 2
    }
    val gateway = Gateway(status)
    val readOk = runSuspend { gateway.read("ok") }
    if (readOk != "up") return "readOk=$readOk"
    val readNull = runSuspend { gateway.read("no") }
    if (readNull != null) return "readNull=$readNull"
    val count = runSuspend { gateway.count(7) }
    if (count != 14) return "count=$count"
    val countPlus = runSuspend { gateway.countPlus(7) }
    if (countPlus != 15) return "countPlus=$countPlus"
    val countThenRead = runSuspend { gateway.countThenRead(3, "ok") }
    if (countThenRead != "up") return "countThenRead=$countThenRead"
    return "OK"
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("Gateway.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));

    let emitted: Vec<(String, Vec<u8>)> = classes.krusty.into_iter().collect();
    let box_class = common::find_box_class(&emitted).expect("Gateway.kt emitted no box()");
    assert_eq!(
        common::run_box(&emitted, &box_class, &[common::stdlib_jar()]),
        Some("OK".to_string())
    );
}

// A `return@label` in a lambda passed to an inline function that is itself called from another
// lambda leaves that outer lambda only, however many inline frames lie between them. The library
// functions are called from library functions that are not inline, so the consumer expands them.

// MODULE: lib
// FILE: Library.kt
package fixture

inline fun attempt(ok: Boolean, onSuccess: () -> Unit, onFailure: () -> Unit) {
    if (ok) onSuccess() else onFailure()
}

inline fun guarded(log: StringBuilder, ok: Boolean) {
    run {
        attempt(ok, { log.append("ok;") }, { log.append("fail;"); return@run })
        log.append("inner;")
    }
    log.append("after;")
}

inline fun twoFramesDeep(log: StringBuilder, ok: Boolean) {
    run {
        attempt(true, {
            attempt(ok, { log.append("ok;") }, { log.append("fail;"); return@run })
            log.append("deep;")
        }, { log.append("never;") })
        log.append("inner;")
    }
    log.append("after;")
}

inline fun leavesTheFunction(log: StringBuilder, ok: Boolean) {
    attempt(ok, { log.append("ok;") }, { log.append("fail;"); return })
    log.append("after;")
}

inline fun retries(log: StringBuilder) {
    val options = mutableListOf(true, false)
    while (true) {
        val ok = options.removeLastOrNull() ?: break
        run {
            attempt(ok, { log.append("ok;") }, { log.append("fail;"); return@run })
            log.append("after;")
        }
    }
}

fun runGuarded(ok: Boolean): String = StringBuilder().also { guarded(it, ok) }.toString()
fun runTwoFramesDeep(ok: Boolean): String = StringBuilder().also { twoFramesDeep(it, ok) }.toString()
fun runLeavesTheFunction(ok: Boolean): String =
    StringBuilder().also { leavesTheFunction(it, ok) }.toString()
fun runRetries(): String = StringBuilder().also { retries(it) }.toString()

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    val results = listOf(
        runGuarded(false) to "fail;after;",
        runGuarded(true) to "ok;inner;after;",
        runTwoFramesDeep(false) to "fail;after;",
        runTwoFramesDeep(true) to "ok;deep;inner;after;",
        runLeavesTheFunction(false) to "fail;",
        runLeavesTheFunction(true) to "ok;after;",
        runRetries() to "fail;ok;after;",
    )
    for ((index, result) in results.withIndex()) {
        if (result.first != result.second) return "Fail $index: ${result.first}"
    }
    return "OK"
}

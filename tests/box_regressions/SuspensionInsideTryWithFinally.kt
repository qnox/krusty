// MODULE: lib
// FILE: Lib.kt
package lib
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*
var pending: Continuation<String>? = null
suspend fun park(): String =
    suspendCoroutineUninterceptedOrReturn { c -> pending = c; COROUTINE_SUSPENDED }
suspend fun failSynchronously(): String = throw IllegalStateException("before pause")
// MODULE: main(lib)
// FILE: Main.kt
import lib.*
import kotlin.coroutines.*

var log = ""

object Done : Continuation<Unit> {
    override val context: CoroutineContext = EmptyCoroutineContext

    override fun resumeWith(result: Result<Unit>) {
        result.getOrThrow()
    }
}

fun launch(block: suspend () -> Unit) {
    block.startCoroutine(Done)
}

fun box(): String {
    launch {
        try {
            log += "[" + park()
        } finally {
            log += "f1"
        }
        try {
            try {
                log += park()
            } finally {
                log += "f2"
            }
        } catch (e: IllegalStateException) {
            log += "<" + e.message
        } finally {
            log += "f3"
        }
        log += "|"
    }
    if (log != "") return "fail: paused early: $log"
    pending!!.resumeWith(Result.success("a"))
    if (log != "[af1") return "fail: after first resume: $log"
    pending!!.resumeWith(Result.failure(IllegalStateException("b")))
    if (log != "[af1f2<bf3|") return "fail: $log"
    launch {
        while (true) {
            try {
                log += failSynchronously()
            } finally {
                break
            }
        }
        log += "forward"
    }
    if (log != "[af1f2<bf3|forward") return "fail: synchronous exit: $log"
    return "OK"
}

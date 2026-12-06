// MODULE: lib
// FILE: Lib.kt
package lib
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*
var pending: Continuation<String>? = null
suspend fun park(): String =
    suspendCoroutineUninterceptedOrReturn { c -> pending = c; COROUTINE_SUSPENDED }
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
        for (round in 0 until 2) {
            try {
                log += "[" + park()
            } catch (e: IllegalStateException) {
                log += "<" + e.message
            }
            log += ";"
        }
        log += "|"
    }
    pending!!.resumeWith(Result.success("a"))
    pending!!.resumeWith(Result.failure(IllegalStateException("b")))
    if (log != "[a;<b;|") return "fail: $log"
    return "OK"
}

// MODULE: lib
// FILE: Lib.kt
package lib
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*
suspend fun failing(): String = throw IllegalStateException("sync")
suspend fun park(): String =
    suspendCoroutineUninterceptedOrReturn { c -> COROUTINE_SUSPENDED }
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

fun box(): String {
    val block: suspend () -> Unit = {
        try {
            log += failing()
        } catch (e: IllegalStateException) {
            log += e.message
        }
        log += ";after"
    }
    block.startCoroutine(Done)
    if (log != "sync;after") return "fail: $log"
    return "OK"
}

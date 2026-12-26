// MODULE: lib
// FILE: Library.kt
package fixtures

suspend fun pause(log: StringBuilder) {
    log.append("p")
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.pause
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun settle(count: Int, log: StringBuilder) {
    for (i in 0 until count) {
        runCatching { pause(log) }
    }
}

fun box(): String {
    val log = StringBuilder()
    suspend { settle(3, log) }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (log.toString() == "ppp") "OK" else "FAIL $log"
}

// TARGET_BACKEND: JVM, WASM_JS
// WITH_STDLIB
// WITH_COROUTINES
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var log = ""

open class Base {
    open suspend fun emit(value: Int) {
        suspendCoroutineUninterceptedOrReturn<Unit> { c -> c.resume(Unit); COROUTINE_SUSPENDED }
        log += "base$value;"
    }
}

suspend fun forever(base: Base, stop: () -> Boolean): Nothing {
    try {
        var i = 0
        while (true) {
            base.emit(i++)
            if (stop()) throw IllegalStateException("stop")
        }
    } finally {
        log += "finally;"
    }
}

fun box(): String {
    var failure: Throwable? = null
    suspend { forever(Base()) { true } }.startCoroutine(Continuation(EmptyCoroutineContext) { failure = it.exceptionOrNull() })
    if (failure?.message != "stop") return "FAIL1: $failure"
    return if (log == "base0;finally;") "OK" else "FAIL2: $log"
}

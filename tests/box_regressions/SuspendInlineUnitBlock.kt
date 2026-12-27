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

inline fun <T> T.alsoUnit(block: (T) -> Unit): T {
    block(this)
    return this
}

suspend fun viaInline(base: Base): Unit? {
    base.alsoUnit { }
    return base.emit(7).let { null }
}

fun box(): String {
    suspend { viaInline(Base()) }.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (log == "base7;") "OK" else "FAIL: $log"
}

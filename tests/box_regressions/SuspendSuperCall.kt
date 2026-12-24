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

class Derived : Base() {
    override suspend fun emit(value: Int) {
        log += "derived;"
        super.emit(value)
    }
}

fun box(): String {
    suspend { Derived().emit(1) }.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (log == "derived;base1;") "OK" else "FAIL: $log"
}

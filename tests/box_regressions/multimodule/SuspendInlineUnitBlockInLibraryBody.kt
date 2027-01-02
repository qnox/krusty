// A library suspend function suspends inside a lambda passed to an inline helper from another
// library, whose call has type `Unit?`, and a module that depends on both calls it.
// MODULE: helper
// WITH_STDLIB
inline fun <R> compute(block: () -> R): R = block()

// MODULE: lib(helper)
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

suspend fun viaInline(base: Base): Unit? {
    compute<Unit?> { base.emit(7) }
    return null
}

// MODULE: main(lib, helper)
// WITH_STDLIB
// WITH_COROUTINES
import kotlin.coroutines.*

fun box(): String {
    suspend { viaInline(Base()) }.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (log == "base7;") "OK" else "FAIL: $log"
}

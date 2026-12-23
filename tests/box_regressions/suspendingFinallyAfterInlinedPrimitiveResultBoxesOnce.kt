// WITH_STDLIB
// An inline function returns a lambda's primitive result from a `try` whose `finally` suspends. The
// result is parked in the coroutine's state as its wrapper, so the function returns that wrapper
// as it is: it is not unboxed and boxed again, and the lambda's closing line follows the box.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

var log = ""

suspend fun lock() {
    log += "l"
}

suspend fun unlock() {
    log += "u"
}

suspend inline fun <T> withLock(action: () -> T): T {
    lock()
    try {
        return action()
    } finally {
        unlock()
    }
}

var current = 5
var wide = 7L

suspend fun readInt(): Int = withLock { current }

suspend fun readLong(): Long = withLock { wide }

suspend fun readNullableInt(): Int? = withLock { current }

fun launch(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var int = 0
    var long = 0L
    var nullable: Int? = null
    launch {
        int = readInt()
        long = readLong()
        nullable = readNullableInt()
    }
    if (int != 5) return "int $int"
    if (long != 7L) return "long $long"
    if (nullable != 5) return "nullable $nullable"
    if (log != "lululu") return "log $log"
    return "OK"
}

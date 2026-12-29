// A `suspend inline` function with a `finally`, expanded from another module at `Unit`: the value of
// the `try` is `Unit`, which the caller returns or discards like any other.
// MODULE: lib
// FILE: Library.kt
package lib

var log = ""

suspend fun lock() {
    log += "l"
}

fun unlock() {
    log += "u"
}

suspend inline fun <T> withLock(action: () -> T): T {
    lock()
    return try {
        action()
    } finally {
        unlock()
    }
}

// MODULE: main(lib)
// FILE: main.kt
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import lib.log
import lib.withLock

fun save(text: String) {
    log += text
}

suspend fun implicit(text: String) = withLock { save(text) }

suspend fun declared(text: String): Unit = withLock { save(text) }

suspend fun anything(text: String): Any? = withLock { save(text) }

suspend fun discarded(text: String) {
    withLock { save(text) }
    save(".")
}

fun launch(block: suspend () -> Any?): Any? {
    var result: Any? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String {
    val results = listOf(
        launch { implicit("a") },
        launch { declared("b") },
        launch { anything("c") },
        launch { discarded("d") },
    )
    if (results.any { it != Unit }) return "Fail: $results"
    return if (log == "laulbulculdu.") "OK" else log
}

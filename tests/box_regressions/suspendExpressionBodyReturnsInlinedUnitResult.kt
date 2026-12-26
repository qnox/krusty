// MODULE: lib
// A suspend function whose expression body is a generic suspend inline call that `Unit` replaces
// the type parameter of returns the inlined result as it is, like any other result of that call
// (`aload`, `areturn`) when it fills an omitted parameter, where a call that declares `Unit`, or omits
// none, runs for effect and returns the singleton.
var log = ""

suspend fun lock() {
    log += "l"
}

fun unlock() {
    log += "u"
}

suspend inline fun <T> withLock(owner: Any? = null, action: () -> T): T {
    lock()
    return try {
        action()
    } finally {
        unlock()
    }
}

fun save(text: String) {
    log += text
}

// MODULE: main(lib)
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun implicit(text: String) = withLock { save(text) }

suspend fun declared(text: String): Unit = withLock { save(text) }

suspend fun anything(text: String): Any? = withLock { save(text) }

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
    )
    if (results.any { it != Unit }) return "Fail: $results"
    return if (log == "laulbulcu") "OK" else log
}

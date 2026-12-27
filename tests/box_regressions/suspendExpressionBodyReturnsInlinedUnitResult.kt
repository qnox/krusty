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

// The same holds where the generic function belongs to this module and is not inline, whether the
// function around the call suspends or not.
fun <T> notInline(owner: Any? = null, action: () -> T): T = action()

fun note() {
    log += "n"
}

class Same {
    fun <T> member(owner: Any? = null, action: () -> T): T = action()

    suspend fun <T> suspending(owner: Any? = null, action: suspend () -> T): T = action()
}

fun plain(): Any? = notInline { note() }

suspend fun sameModule() = notInline { note() }

suspend fun sameModuleMember(same: Same) = same.member { note() }

suspend fun sameModuleSuspending(same: Same) = same.suspending { note() }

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
        plain(),
        launch { sameModule() },
        launch { sameModuleMember(Same()) },
        launch { sameModuleSuspending(Same()) },
    )
    if (results.any { it != Unit }) return "Fail: $results"
    return if (log == "laulbulcunnnn") "OK" else log
}

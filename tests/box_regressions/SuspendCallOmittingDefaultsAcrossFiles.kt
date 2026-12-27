// A suspend call that omits defaulted arguments of a declaration in another file of the module.
// FILE: declaration.kt
import kotlin.coroutines.*

suspend fun String.twice(prefix: String = "<", suffix: String = ">"): String =
    suspendCoroutine { it.resume(prefix + this + this + suffix) }

// FILE: caller.kt
import kotlin.coroutines.*

class Caller {
    suspend fun run(value: String): String = value.twice(suffix = "!")
}

fun box(): String {
    var result = "none"
    suspend { result = Caller().run("a") }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "<aa!") "OK" else "FAIL $result"
}

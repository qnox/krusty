// MODULE: lib
// FILE: Library.kt
package fixtures

class Box<T>(val v: T, val tag: String) {
    inline fun one(g: (T, String) -> Unit) {
        val a = v
        g(a, tag)
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.*

suspend fun pause(text: String): String {
    suspendCoroutine<Unit> { it.resume(Unit) }
    return text
}

class Out<Z>(val b: Box<Z>) {
    inner class In {
        suspend fun g(): String {
            var s = ""
            b.one { x, t -> s += pause("[$x$t]") }
            return s
        }
    }
}

fun box(): String {
    var result = "not run"
    suspend { Out(Box(1, "a")).In().g() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == "[1a]") "OK" else result
}

// KOTLINC_VERSION: [2.5.0,)
// A lambda written in the program is passed to a suspend inline function of its own, which hands it
// on inside another lambda to a library's suspend inline function. The lambda's lines are the
// program's own lines: kotlinc maps them as they are, not through a source-map file of the lambda's
// class.
// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

suspend inline fun forward(register: (Int) -> Unit, value: Int): Int {
    register(value)
    return value
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend inline fun passOn(value: Int, register: (Int) -> Unit): Int =
    forward({ register(it) }, value)

suspend fun twice(log: StringBuilder): Int {
    val first = passOn(1) { log.append("a$it") }
    val second = passOn(2) { log.append("b$it") }
    return first + second
}

fun box(): String {
    val log = StringBuilder()
    var result = -1
    val body: suspend () -> Int = { twice(log) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (log.toString() == "a1b2" && result == 3) "OK" else "$log $result"
}

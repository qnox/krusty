// MODULE: lib
// FILE: Library.kt
package fixtures

abstract class Gate {
    abstract suspend fun enter(owner: Any? = null): Boolean
}

class Open : Gate() {
    override suspend fun enter(owner: Any?): Boolean = owner == null
}

class Inverted : Gate() {
    override suspend fun enter(owner: Any?): Boolean = owner != null
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.*

suspend fun check(): String {
    val open: Gate = Open()
    if (!open.enter()) return "Fail open"
    val inverted: Gate = Inverted()
    if (inverted.enter()) return "Fail inverted"
    if (!inverted.enter("x")) return "Fail supplied"
    return "OK"
}

fun box(): String {
    var result = "not run"
    suspend { check() }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

// MODULE: lib
// FILE: Lib.kt
package lib

sealed class Event {
    abstract suspend fun release(): String

    class Part(val name: String) : Event() {
        override suspend fun release(): String = "part:$name"
    }

    class Other : Event() {
        override suspend fun release(): String = "other"
    }
}

class Reader {
    private suspend fun data(part: Event.Part): String = part.name

    suspend fun read(event: Event): String? =
        try {
            when (event) {
                is Event.Part -> data(event)
                else -> {
                    event.release()
                    null
                }
            }
        } catch (cause: Throwable) {
            event.release()
            throw cause
        }
}

// MODULE: main(lib)
// FILE: main.kt
import kotlin.coroutines.*
import lib.*

fun box(): String {
    var result = "none"
    val block: suspend () -> Unit = {
        val a = Reader().read(Event.Part("x"))
        val b = Reader().read(Event.Other())
        result = "$a $b"
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "x null") "OK" else "FAIL: $result"
}

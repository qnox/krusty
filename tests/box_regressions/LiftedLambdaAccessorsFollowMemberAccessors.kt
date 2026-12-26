// A private member read from a lambda kotlinc lifts out of a suspend lambda (`invokeSuspend$lambda$0`)
// gets its `access$` method after those the class's other code asks for, not at the lambda's place:
// the lifted method is visited last, even when its read and a read of another member share a line.
// MODULE: lib
class Gate {
    var depth = 0

    suspend fun lock(owner: Any?) {
        depth++
    }

    fun unlock(owner: Any?) {
        depth--
    }
}

suspend inline fun <T> Gate.withLock(owner: Any? = null, action: () -> T): T {
    lock(owner)
    try {
        return action()
    } finally {
        unlock(owner)
    }
}

// MODULE: main(lib)
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun launch(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

class Builder {
    private val gate = Gate()
    private val inFlight = mutableSetOf<String>()

    fun build(tag: String) {
        inFlight.add(tag)
        launch {
            val removed = gate.withLock { inFlight.remove(tag) }
            if (!removed) throw IllegalStateException("missing")
        }
    }

    fun pending() = inFlight.size
}

fun box(): String {
    val builder = Builder()
    builder.build("a")
    return if (builder.pending() == 0) "OK" else "Fail: ${builder.pending()}"
}

// A suspend lambda of a generic function suspends while its frame holds values whose type names
// the function's type parameter: a captured `var` and a local, each of type `Listener<E>?`.
import kotlin.coroutines.*

class Listener<E>(val value: E) {
    var completed = false

    fun complete() {
        completed = true
    }
}

class Started<E>(val listener: Listener<E>?)

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun <E : Any> start(value: E, save: (Continuation<String>) -> Unit): Started<E> {
    var listener: Listener<E>? = null
    builder {
        val own: Listener<E>? = Listener(value)
        listener = own
        suspendCoroutine<String> { continuation -> save(continuation) }
        own?.complete()
    }
    return Started(listener)
}

fun box(): String {
    var saved: Continuation<String>? = null
    val started = start("x") { saved = it }
    val listener = started.listener ?: return "no listener"
    if (listener.value != "x") return "wrong value ${listener.value}"
    if (listener.completed) return "completed too early"
    saved!!.resumeWith(Result.success("OK"))
    return if (listener.completed) "OK" else "not completed"
}

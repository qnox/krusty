// A library suspend function expands an inline function whose lambda arguments produce a value
// class and whose empty branch suspends. The expansion's result local is typed by the value class
// and starts as the `null` placeholder; entering the state machine must not read that placeholder
// as a box.

// MODULE: lib
// FILE: Library.kt
package fixture

import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Outcome<out T> internal constructor(private val holder: Any?) {
    class Failed

    val isSuccess: Boolean get() = holder !is Failed

    @Suppress("UNCHECKED_CAST")
    fun getOrNull(): T? = if (holder !is Failed) holder as T else null

    companion object {
        internal fun <E> success(value: E): Outcome<E> = Outcome(value)
        internal fun <E> failure(): Outcome<E> = Outcome(Failed())
    }
}

fun runToCompletion(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

class Cell<E>(private var item: Any?) {
    @Suppress("UNCHECKED_CAST")
    private inline fun <R> take(onElement: (E) -> R, onEmpty: () -> R): R {
        while (true) {
            val current = item
            return when {
                current == null -> onEmpty()
                else -> onElement(current as E)
            }
        }
    }

    private suspend fun wait(): Outcome<E> = kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn { Outcome.failure<E>() }

    suspend fun takeSuspending(): Outcome<E> = take({ element -> Outcome.success(element) }, { wait() })
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    var result = "not run"
    runToCompletion {
        val full = Cell<String>("a").takeSuspending()
        val empty = Cell<String>(null).takeSuspending()
        result = if (full.getOrNull() == "a" && full.isSuccess && !empty.isSuccess) "OK" else "fail ${full.getOrNull()} ${empty.isSuccess}"
    }
    return result
}

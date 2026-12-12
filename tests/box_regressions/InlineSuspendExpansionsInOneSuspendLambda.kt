// Two expansions of a suspend inline function in the same suspend lambda. Each expansion declares
// closures both directly and inside another inline function's lambda, around a captured `var`
// whose type names the function's reified parameter. Each expansion's lifted helpers and closure
// classes belong to that expansion: they neither clash with the other's nor fall back to the
// declaration's own closure class.
import kotlin.coroutines.*

class Listener<E> {
    var completed = false
    fun complete() { completed = true }
}

class Channel {
    var delivered = 0

    // Delivers its one event at once, so nothing here ever suspends.
    fun <E : Any> subscribe(handler: (String) -> Boolean): Listener<E> {
        delivered++
        handler("event$delivered-")
        return Listener()
    }
}

class Scope(val name: String)

suspend fun <T> scoped(block: suspend Scope.() -> T): T = Scope("scope").block()

suspend inline fun <reified E : Any> Channel.next(suffix: String = "!"): String =
    scoped {
        suspendCoroutine { cont ->
            var listener: Listener<E>? = null
            listener = this@next.subscribe<E> { event ->
                try {
                    cont.resume(event + name + suffix)
                } finally {
                    listener?.complete()
                }
                true
            }
        }
    }

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    val channel = Channel()
    var result = "fail"
    builder {
        val first = channel.next<String>()
        val second = channel.next<Int>("?")
        result = first + second
    }
    return if (result == "event1-scope!event2-scope?" && channel.delivered == 2) "OK" else result
}

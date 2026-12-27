// WITH_STDLIB
// A public `suspend inline` function keeps a `$$forInline` copy that is never optimized, so the copy
// shows everything the inliner writes for the inline calls nested in it.
// MODULE: lib
import kotlin.coroutines.*

class Source {
    suspend fun fill(): Int = 3
    suspend fun drain() {}
}

inline fun <R> answer(block: () -> R): R = block()

inline fun each(block: () -> Unit) {
    block()
}

suspend inline fun Source.assigned(): Int {
    var result = 0
    run { result = fill() }
    return result
}

suspend inline fun Source.answered(): Int {
    val result = answer {
        fill()
    }
    return result
}

suspend inline fun Source.discarded(): Int {
    each {
        drain()
    }
    each {
        fill()
    }
    return 3
}

suspend inline fun Source.plain(seed: Int): Int {
    var result = 0
    seed.let { result = it }
    result.also { require(it >= 0) }
    return result
}

// MODULE: main(lib)
import kotlin.coroutines.*

fun box(): String {
    var total = 0
    val source = Source()
    val parts = listOf<suspend () -> Int>(
        { source.assigned() },
        { source.answered() },
        { source.discarded() },
        { source.plain(3) },
    )
    for (part in parts) {
        part.startCoroutine(Continuation(EmptyCoroutineContext) { total += it.getOrThrow() })
    }
    return if (total == 12) "OK" else "FAIL: $total"
}

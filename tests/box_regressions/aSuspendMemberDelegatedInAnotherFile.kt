// WITH_STDLIB
// A suspend member that a class of another file supplies by delegation is called like any other
// suspend member: from a suspend block or function, where it completes at once or resumes later,
// through the delegating class or one extending it, which may override it.

// FILE: parents.kt
import kotlin.coroutines.*

var pending: (() -> Unit)? = null

suspend fun <T> later(value: T): T =
    suspendCoroutine { continuation -> pending = { continuation.resume(value) } }

interface Source<T> {
    suspend fun next(step: Int): T
    suspend fun describe(): Any
    suspend fun reset()
}

class Counter(var value: Int) : Source<Int> {
    override suspend fun next(step: Int): Int {
        value = later(value + step)
        return value
    }
    override suspend fun describe(): Any = "at $value"
    override suspend fun reset() {
        value = later(0)
    }
}

open class Delegating(source: Source<Int>) : Source<Int> by source

open class Inheriting(source: Source<Int>) : Delegating(source)

// FILE: main.kt
import kotlin.coroutines.*

class Overriding(source: Source<Int>) : Inheriting(source) {
    override suspend fun next(step: Int): Int = step * 10
    override suspend fun describe(): String = later("overriding")
}

suspend fun steps(source: Delegating): String {
    val first = source.next(1)
    val second = source.next(first)
    val described = source.describe()
    source.reset()
    return "$first $second $described ${source.describe()}"
}

fun run(block: suspend () -> String): String {
    var result = "unfinished"
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    while (true) {
        val resume = pending ?: return result
        pending = null
        resume()
    }
}

fun box(): String {
    val plain = run { steps(Delegating(Counter(2))) }
    if (plain != "3 6 at 6 at 0") return plain
    val inherited = Inheriting(Counter(4))
    val direct = run { "${inherited.next(3)} ${inherited.describe()}" }
    if (direct != "7 at 7") return direct
    val overridden = run { steps(Overriding(Counter(1))) }
    if (overridden != "10 100 overriding overriding") return overridden
    return "OK"
}

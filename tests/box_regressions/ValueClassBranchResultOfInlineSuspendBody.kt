// WITH_STDLIB
// A generic suspend inline function whose result comes from two branches hands over the value
// class's box on each, so whoever takes the result unboxes it. A `T?` result does the same beside
// its `null`.

import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: Int)

suspend inline fun <T> cond(c: Boolean, a: () -> T, b: () -> T): T = if (c) a() else b()

suspend inline fun <T : Any> maybe(c: Boolean, block: () -> T): T? = if (c) block() else null

suspend fun compute(): String {
    val first = cond(true, { N(6) }, { N(7) })
    val second = cond(false, { N(6) }, { N(7) })
    val present = maybe(true) { N(9) }?.n
    val absent = maybe(false) { N(9) }
    return "" + first.n + second.n + present + absent
}

fun box(): String {
    var result = "not run"
    suspend { compute() }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "679null") "OK" else result
}

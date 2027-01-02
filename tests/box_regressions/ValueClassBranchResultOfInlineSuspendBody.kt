// WITH_STDLIB
// A generic suspend inline function whose result comes from two branches hands over the value
// class's box on each, so whoever takes the result unboxes it. A `T?` result does the same beside
// its `null`.

import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: Int)

suspend inline fun <T> cond(c: Boolean, a: () -> T, b: () -> T): T = if (c) a() else b()

suspend inline fun <T : Any> maybe(c: Boolean, block: () -> T): T? = if (c) block() else null

suspend inline fun <T> once(block: () -> T): T = block()

suspend inline fun <T> w1(i: Int, a: () -> T, b: () -> T): T =
    when (i) {
        0 -> a()
        1 -> b()
        else -> throw Exception("w")
    }

suspend inline fun <T> w2(i: Int, a: () -> T, b: () -> T): T =
    when {
        i == 0 -> a()
        i == 1 -> b()
        else -> throw Exception("w")
    }

suspend inline fun <T> w3(i: Int, a: () -> T, b: () -> T): T =
    when (i) {
        0 -> a()
        else -> b()
    }

// The lambda's own conditional joins on the carrier, and is boxed once after the join.
suspend fun inLambda(c: Boolean): Int = once { if (c) N(1) else N(2) }.n

suspend fun compute(): String {
    val first = cond(true, { N(6) }, { N(7) })
    val second = cond(false, { N(6) }, { N(7) })
    val present = maybe(true) { N(9) }?.n
    val absent = maybe(false) { N(9) }
    val fromSwitch = w1(1, { N(3) }, { N(4) }).n
    val fromChain = w2(1, { N(3) }, { N(4) }).n
    val fromDefault = w3(1, { N(3) }, { N(4) }).n
    return "" + first.n + second.n + present + absent + inLambda(true) + fromSwitch + fromChain + fromDefault
}

fun box(): String {
    var result = "not run"
    suspend { compute() }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "679null1444") "OK" else result
}

// WITH_STDLIB
// A generic suspend inline function's result is an erased type parameter, so a value class its
// lambda produces is boxed once the lambda's locals end and before the expanded frame closes.
// A parameter declared with the type parameter holds the box too.

import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: Int)

suspend inline fun <T> run1(block: () -> T): T = block()

suspend inline fun <T> keep(x: T): T = x

fun show(x: Any): String = x.toString()

suspend fun compute(): String {
    val id = run1 { Id("a") }
    val n = run1 { N(1) }
    val kept = keep(Id("k"))
    val used = show(run1 { N(2) })
    return id.s + n.n + kept.s + used
}

fun box(): String {
    var result = "not run"
    suspend { compute() }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "a1kN(n=2)") "OK" else result
}

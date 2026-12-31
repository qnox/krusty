// WITH_STDLIB
// A generic suspend inline function's result is an erased type parameter, so a value class its
// lambda produces is boxed once the lambda's locals end and before the expanded frame closes.

import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: Int)

suspend inline fun <T> run1(block: () -> T): T = block()

fun show(x: Any): String = x.toString()

suspend fun compute(): String {
    val id = run1 { Id("a") }
    val n = run1 { N(1) }
    val used = show(run1 { N(2) })
    val branched = run1 {
        val x = Id("q")
        val y = N(8)
        if (y.n > 3) x else Id("")
    }
    return id.s + n.n + used + branched.s
}

fun box(): String {
    var result = "not run"
    suspend { compute() }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "a1N(n=2)q") "OK" else result
}

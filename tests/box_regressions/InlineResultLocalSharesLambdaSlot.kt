// WITH_STDLIB
// A local of an expanded suspend inline body that is initialized by the caller's lambda takes its
// slot after the lambda's frame: the lambda's locals share that slot, as kotlinc's inliner lays
// them out.

import kotlin.coroutines.*

suspend inline fun <T> direct(block: () -> T): T {
    val r = block()
    return r
}

suspend inline fun declaredBefore(block: () -> String): String {
    val a = 1
    var r = block()
    return r + a
}

suspend inline fun inExpression(block: () -> String): String {
    val r = "x" + block()
    return r
}

suspend inline fun twice(block: (Int) -> String): String {
    val r = block(2)
    val s = block(3)
    return r + s
}

suspend fun compute(): String {
    val first = direct {
        val q = "a"
        q
    }
    val second = declaredBefore {
        val q = "b"
        q
    }
    val third = inExpression {
        val q = "c"
        q
    }
    val fourth = twice {
        val q = "d$it"
        q
    }
    return first + second + third + fourth
}

fun box(): String {
    var result = "not run"
    suspend { compute() }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "ab1xcd2d3") "OK" else result
}

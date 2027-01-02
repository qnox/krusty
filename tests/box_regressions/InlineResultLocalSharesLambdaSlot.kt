// WITH_STDLIB
// A local of an expanded suspend inline body that is initialized by the caller's lambda takes its
// slot after the initializer. kotlinc's inliner gives it the first slot of the lambda's frame when
// the lambda captures nothing and that slot is as wide as the local, and one past the frame
// otherwise.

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

suspend inline fun long(block: () -> Long): Long {
    val r = block()
    val s = r + 1
    return s
}

suspend inline fun <T> fromLong(block: (Long) -> T): T {
    val r = block(4L)
    return r
}

suspend fun captured(p: Int, q: Long): String {
    val local = direct {
        val w = p
        w
    }
    val parameter = direct { p }
    val wide = long { q }
    val withParameter = direct<Long> { q + 1 }
    return "" + local + parameter + wide + withParameter
}

suspend fun wideFrames(): String {
    val wider = long {
        val w = 1L
        w
    }
    val narrower = fromLong {
        val w = "e"
        w + it
    }
    return "" + wider + narrower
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
    return first + second + third + fourth + captured(5, 6L) + wideFrames()
}

fun box(): String {
    var result = "not run"
    suspend { compute() }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "ab1xcd2d355772e4") "OK" else result
}

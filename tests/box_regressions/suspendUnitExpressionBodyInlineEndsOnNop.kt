// WITH_STDLIB
// WITH_COROUTINES
import helpers.*
import kotlin.coroutines.*

var seen = 0

suspend fun foo(x: Int) { seen += x }

suspend inline fun run1(
    x: Int
): Unit =
    foo(
        x
    )

suspend fun bar() {
    run1(1)
}

fun builder(c: suspend () -> Unit) {
    c.startCoroutine(object : Continuation<Unit> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
    })
}

fun box(): String {
    builder { bar() }
    return if (seen == 1) "OK" else "FAIL"
}

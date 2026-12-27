// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun interface Susp {
    suspend fun run(): String
}

fun interface SuspendRunnable {
    suspend fun invoke()
}

fun interface SuspendTransform {
    suspend fun apply(value: Int): Int
}

fun <T> runBlocking(c: suspend () -> T): T {
    var res: T? = null
    c.startCoroutine(Continuation(EmptyCoroutineContext) {
        res = it.getOrThrow()
    })
    return res!!
}

var ran = false

suspend fun ok(): String = "OK"

suspend fun twice(value: Int): Int = value * 2

fun mark() {
    ran = true
}

fun plus(value: Int, extra: Int = 1): Int = value + extra

fun box(): String {
    val suspendReference = Susp(::ok)
    val adapted = SuspendRunnable(::mark)
    val transform = SuspendTransform(::twice)
    val withDefault = SuspendTransform(::plus)

    val result = runBlocking {
        adapted.invoke()
        suspendReference.run() + transform.apply(4) + withDefault.apply(5)
    }

    if (!ran) return "FAIL: the adapted reference did not run"
    return if (result == "OK86") "OK" else "FAIL: $result"
}

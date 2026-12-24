import kotlin.coroutines.*

fun interface Suspending : suspend (Int) -> Int

fun wrapSuspending(f: suspend (Int) -> Int) = Suspending(f)

fun box(): String {
    val doubling = wrapSuspending { it * 2 }
    var suspended = "unset"
    val body: suspend () -> Unit = { suspended = doubling(5).toString() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (suspended == "10") "OK" else "Suspending: $suspended"
}

import kotlin.coroutines.*

fun interface Suspending : suspend (Int) -> Int

fun box(): String {
    val s = Suspending { it * 2 }
    var r = "unset"
    val body: suspend () -> Unit = { r = s(5).toString() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (r == "10") "OK" else r
}

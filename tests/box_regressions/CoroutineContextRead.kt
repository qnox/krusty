import kotlin.coroutines.*

object MarkerKey : CoroutineContext.Key<Marker>

object Marker : AbstractCoroutineContextElement(MarkerKey)

var result = "fail"

fun builder(context: CoroutineContext, c: suspend () -> String) {
    c.startCoroutine(Continuation(context) { result = it.getOrThrow() })
}

inline fun <T> inlined(block: () -> T): T = block()

suspend fun currentContext(): CoroutineContext = coroutineContext

suspend fun inInlinedLambda(): Boolean = inlined { coroutineContext === Marker }

suspend fun withArguments(a: Int, b: Int): String = if (coroutineContext === Marker) "$a$b" else "bad"

var captured: Continuation<Unit>? = null

suspend fun suspendThenRead(): CoroutineContext {
    kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn<Unit> {
        captured = it
        kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
    }
    return coroutineContext
}

fun box(): String {
    builder(Marker) { if (currentContext() === Marker) "OK" else "fail call" }
    if (result != "OK") return result
    builder(Marker) { if (inInlinedLambda()) "OK" else "fail inline" }
    if (result != "OK") return result
    builder(Marker) { withArguments(1, 2) }
    if (result != "12") return "fail arguments $result"
    builder(Marker) { if (coroutineContext === Marker) "OK" else "fail lambda" }
    if (result != "OK") return result
    result = "unset"
    builder(Marker) { if (suspendThenRead() === Marker) "OK" else "fail resumed" }
    if (result != "unset") return "fail ran early"
    captured!!.resume(Unit)
    return result
}

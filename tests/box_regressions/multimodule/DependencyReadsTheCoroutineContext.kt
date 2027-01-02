// A library `suspend` function reads `coroutineContext`: directly, after a suspension, and inside
// a suspend lambda. The consumer puts an element into the context and checks what the library saw.
// MODULE: lib
import kotlin.coroutines.*

class Resumer {
    var pending: Continuation<Unit>? = null
}

suspend fun suspendHere(resumer: Resumer) {
    suspendCoroutine<Unit> { resumer.pending = it }
}

suspend fun <T> inContext(block: suspend () -> T): T = block()

suspend fun readContext(resumer: Resumer, key: CoroutineContext.Key<*>): String {
    val before = coroutineContext[key] != null
    suspendHere(resumer)
    val after = coroutineContext[key] != null
    val inside = inContext { coroutineContext[key] != null }
    return "before=$before after=$after inside=$inside"
}

// MODULE: main(lib)
import kotlin.coroutines.*

class Marker : AbstractCoroutineContextElement(Key) {
    companion object Key : CoroutineContext.Key<Marker>
}

fun box(): String {
    val resumer = Resumer()
    var seen = "none"
    val body: suspend () -> Unit = {
        seen = readContext(resumer, Marker.Key)
    }
    body.startCoroutine(Continuation(Marker()) { it.getOrThrow() })
    if (seen != "none") return "FAIL: completed before the suspension: $seen"
    val pending = resumer.pending ?: return "FAIL: the library never suspended"
    pending.resume(Unit)
    return if (seen == "before=true after=true inside=true") "OK" else "FAIL: $seen"
}

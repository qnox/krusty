// A library class overrides a generic `suspend` member of an interface another library declares. The main
// module calls it through the interface from a coroutine whose context is read after the member
// has suspended, so the continuation must travel through the override's bridge.
// MODULE: api
interface Awaiting {
    suspend fun <R> await(value: Int, transform: (Int) -> R): R
}

// MODULE: lib(api)
import kotlin.coroutines.*

class Resumer {
    var pending: Continuation<Unit>? = null
}

private class Hidden(private val resumer: Resumer) : Awaiting {
    override suspend fun <R> await(value: Int, transform: (Int) -> R): R {
        suspendCoroutine<Unit> { resumer.pending = it }
        return transform(value + 1)
    }
}

fun make(resumer: Resumer): Awaiting = Hidden(resumer)

// MODULE: main(lib, api)
import kotlin.coroutines.*

class Marker : AbstractCoroutineContextElement(Key) {
    companion object Key : CoroutineContext.Key<Marker>
}

fun box(): String {
    val resumer = Resumer()
    val awaiting: Awaiting = make(resumer)
    var answer = -1
    var seen = false
    val body: suspend () -> Unit = {
        answer = awaiting.await(41) { it }
        seen = coroutineContext[Marker] != null
    }
    body.startCoroutine(Continuation(Marker()) { it.getOrThrow() })
    if (answer != -1) return "FAIL: completed before the suspension: $answer"
    val pending = resumer.pending ?: return "FAIL: the member never suspended"
    pending.resume(Unit)
    return if (answer == 42 && seen) "OK" else "FAIL: answer=$answer seen=$seen"
}

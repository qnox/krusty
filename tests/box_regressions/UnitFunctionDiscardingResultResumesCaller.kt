import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*
var parked: Continuation<Int>? = null
var observed: Any? = "unset"
class Gauge {
    suspend fun count(): Int =
        suspendCoroutineUninterceptedOrReturn { parked = it; COROUTINE_SUSPENDED }
    suspend fun tick(): Unit {
        count()
    }
}
class Observer : Continuation<Unit> {
    override val context: CoroutineContext get() = EmptyCoroutineContext
    override fun resumeWith(result: Result<Unit>) { observed = result.getOrNull() }
}
fun box(): String {
    Gauge::tick.startCoroutine(Gauge(), Observer())
    if (observed != "unset") return "completed before resuming: $observed"
    parked!!.resume(7)
    return if (observed === Unit) "OK" else "observed $observed"
}

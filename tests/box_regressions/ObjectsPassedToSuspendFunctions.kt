// WITH_STDLIB
// An object a suspend function builds and hands to suspend callees: one that only reads it, one that
// keeps it, and a collection while they wait. The kept one must stay valid after its creator is done.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Span(val name: String, var count: Int)

class Parker {
    var waiting: Continuation<Unit>? = null
    suspend fun park() { suspendCoroutineUninterceptedOrReturn<Unit> { c -> waiting = c; COROUTINE_SUSPENDED } }
    fun resumeAll() { while (waiting != null) { val c = waiting!!; waiting = null; c.resume(Unit) } }
}

var kept: Span? = null

fun churn(): Int {
    var total = 0
    for (i in 0 until 3000) { val list = ArrayList<String>(); list.add("filler" + i); total += list.size }
    return total
}

suspend fun record(p: Parker, s: Span): Int { p.park(); churn(); s.count += 1; return s.count + s.name.length }
suspend fun retain(p: Parker, s: Span): Int { p.park(); kept = s; return s.count }

suspend fun reads(p: Parker): Int {
    val s = Span("abc", 1)
    p.park()
    churn()
    val r = record(p, s)
    return r * 10 + s.count
}

suspend fun keeps(p: Parker): Int {
    val s = Span("kept", 5)
    p.park()
    return retain(p, s)
}

fun <T> run(p: Parker, block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    p.resumeAll()
    return result!!.getOrThrow()
}

fun box(): String {
    var p = Parker()
    val a = run(p) { reads(p) }
    if (a != 52) return "Fail: reads $a"
    p = Parker()
    val b = run(p) { keeps(p) }
    if (b != 5) return "Fail: keeps $b"
    churn()
    if (kept!!.name != "kept" || kept!!.count != 5) return "Fail: kept object changed"
    return "OK"
}

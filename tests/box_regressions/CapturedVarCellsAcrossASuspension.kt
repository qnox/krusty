// WITH_STDLIB
// A captured `var` whose cell no closure keeps, held by a coroutine while it waits and a
// collection runs; and one a closure does keep, which must stay shared with that closure.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

inline fun <T> Iterable<T>.each(block: (T) -> Unit) { for (x in this) block(x) }

class Parker {
    var waiting: Continuation<Unit>? = null
    suspend fun park() { suspendCoroutineUninterceptedOrReturn<Unit> { c -> waiting = c; COROUTINE_SUSPENDED } }
    fun resumeAll() { while (waiting != null) { val c = waiting!!; waiting = null; c.resume(Unit) } }
}

var kept: (() -> String)? = null

fun churn(): Int {
    var total = 0
    for (i in 0 until 3000) { val list = ArrayList<String>(); list.add("filler" + i); total += list.size }
    return total
}

suspend fun sums(p: Parker, xs: List<Int>): Int {
    var sum = 0
    p.park()
    churn()
    xs.each { sum += it }
    p.park()
    churn()
    xs.each { sum += it * 10 }
    return sum
}

suspend fun words(p: Parker): String {
    var text = "a" + 1
    p.park()
    churn()
    listOf("b", "c").each { text += it }
    p.park()
    churn()
    return text
}

suspend fun shared(p: Parker): String {
    var text = "s"
    p.park()
    kept = { text += "!"; text }
    listOf("x").each { text += it }
    p.park()
    return text
}

fun <T> run(p: Parker, block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    p.resumeAll()
    return result!!.getOrThrow()
}

fun box(): String {
    var p = Parker()
    val s = run(p) { sums(p, listOf(1, 2, 3)) }
    if (s != 66) return "Fail: sums $s"
    p = Parker()
    val w = run(p) { words(p) }
    if (w != "a1bc") return "Fail: words $w"
    p = Parker()
    val h = run(p) { shared(p) }
    if (h != "sx") return "Fail: shared $h"
    if (kept!!() != "sx!" || kept!!() != "sx!!") return "Fail: kept"
    return "OK"
}

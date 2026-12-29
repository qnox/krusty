// WITH_STDLIB
// The iterator of a `for` loop whose body suspends: the list is made by the loop's own header, so
// the iterator is all that holds it while the coroutine waits and a collection runs.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Parker {
    var waiting: Continuation<Unit>? = null
    suspend fun park() { suspendCoroutineUninterceptedOrReturn<Unit> { c -> waiting = c; COROUTINE_SUSPENDED } }
    fun resumeAll() { while (waiting != null) { val c = waiting!!; waiting = null; c.resume(Unit) } }
}

fun churn(): Int {
    var total = 0
    for (i in 0 until 3000) { val list = ArrayList<String>(); list.add("filler" + i); total += list.size }
    return total
}

fun fresh(n: Int): List<String> { val list = ArrayList<String>(); for (i in 0 until n) list.add("item" + i); return list }

suspend fun joined(p: Parker, n: Int): String {
    val sb = StringBuilder()
    for (item in fresh(n)) { p.park(); churn(); sb.append(item).append(',') }
    return sb.toString()
}

suspend fun nested(p: Parker): Int {
    var sum = 0
    for (a in listOf(1, 2, 3)) { for (b in listOf(10, 20)) { p.park(); sum += a * b } }
    return sum
}

suspend fun sequential(p: Parker): Int {
    var sum = 0
    for (a in listOf(1, 2)) { p.park(); sum += a }
    for (b in listOf(5, 6)) { p.park(); sum += b }
    return sum
}

suspend fun mutated(p: Parker, xs: ArrayList<Int>): String {
    try {
        for (x in xs) { p.park(); if (x == 2) xs.add(9) }
    } catch (e: ConcurrentModificationException) { return "cme" }
    return "no cme"
}

fun <T> run(p: Parker, block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    p.resumeAll()
    return result!!.getOrThrow()
}

fun box(): String {
    var p = Parker()
    val j = run(p) { joined(p, 4) }
    if (j != "item0,item1,item2,item3,") return "Fail: joined $j"
    p = Parker()
    val n = run(p) { nested(p) }
    if (n != 180) return "Fail: nested $n"
    p = Parker()
    val s = run(p) { sequential(p) }
    if (s != 14) return "Fail: sequential $s"
    p = Parker()
    val m = run(p) { mutated(p, arrayListOf(1, 2, 3)) }
    if (m != "cme") return "Fail: mutated $m"
    return "OK"
}

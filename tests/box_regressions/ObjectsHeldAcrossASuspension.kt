// WITH_STDLIB
// An object a suspend function builds, holds across a suspension and only reads, writes or hands
// to functions that cannot keep it, next to one that is kept by a global, one built each round of
// a loop that suspends, and a collection that runs while the objects wait.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Span(val name: String, var count: Int) {
    var note: String? = null
    fun add(n: Int) { count += n }
    fun summary(): String = name + ":" + count + ":" + note
}

var kept: Span? = null

fun read(s: Span): Int = s.count
fun bump(s: Span) { s.count += 1 }
fun keep(s: Span) { kept = s }

class Parker {
    var waiting: Continuation<Unit>? = null
    suspend fun park() { suspendCoroutineUninterceptedOrReturn<Unit> { c -> waiting = c; COROUTINE_SUSPENDED } }
    fun resume() { val c = waiting!!; waiting = null; c.resume(Unit) }
}

fun churn(): Int {
    var total = 0
    for (i in 0 until 2000) { val list = ArrayList<String>(); list.add("filler" + i); total += list.size }
    return total
}

suspend fun held(p: Parker, label: String): String {
    val s = Span(label, 1)
    s.note = "n" + label
    bump(s)
    p.park()
    churn()
    s.add(read(s))
    return s.summary()
}

suspend fun keptOne(p: Parker): Int {
    val s = Span("kept", 10)
    keep(s)
    p.park()
    s.add(5)
    return kept!!.count
}

suspend fun perRound(p: Parker, rounds: Int): Int {
    var sum = 0
    for (i in 0 until rounds) {
        val s = Span("r" + i, i)
        p.park()
        churn()
        sum += read(s) + s.name.length
    }
    return sum
}

suspend fun notSuspendedOver(p: Parker): Int {
    val s = Span("plain", 3)
    bump(s)
    return s.count
}

fun <T> run(p: Parker, resumes: Int, block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    for (i in 0 until resumes) p.resume()
    return result!!.getOrThrow()
}

fun box(): String {
    var p = Parker()
    val a = run(p, 1) { held(p, "a") }
    if (a != "a:4:na") return "Fail: held $a"

    p = Parker()
    val k = run(p, 1) { keptOne(p) }
    if (k != 15 || kept!!.name != "kept") return "Fail: kept $k"

    p = Parker()
    val r = run(p, 5) { perRound(p, 5) }
    if (r != 0 + 1 + 2 + 3 + 4 + 2 * 5) return "Fail: rounds $r"

    p = Parker()
    val n = run(p, 0) { notSuspendedOver(p) }
    if (n != 4) return "Fail: plain $n"

    // Several coroutines waiting at once keep their own objects.
    val parkers = Array(3) { Parker() }
    val results = arrayOfNulls<String>(3)
    for (i in 0 until 3) {
        val q = parkers[i]
        val block: suspend () -> Unit = { results[i] = held(q, "c" + i) }
        block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    }
    for (i in 2 downTo 0) parkers[i].resume()
    for (i in 0 until 3) if (results[i] != "c" + i + ":4:nc" + i) return "Fail: waiting ${results[i]}"
    return "OK"
}

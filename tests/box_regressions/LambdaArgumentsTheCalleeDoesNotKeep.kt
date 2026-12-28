// A lambda handed to a function that only calls it, from a plain function, from a loop and from a
// suspend function; and one the callee keeps, which must still work after the call.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var kept: (() -> Int)? = null

fun twice(f: () -> Int): Int = f() + f()
fun keep(f: () -> Int): Int { kept = f; return f() }

fun plain(n: Int): Int = twice { n + 1 }

fun looped(n: Int): Int {
    var total = 0
    for (i in 0 until n) total += twice { i * 2 }
    return total
}

class Parker {
    var waiting: Continuation<Unit>? = null
    suspend fun park() { suspendCoroutineUninterceptedOrReturn<Unit> { c -> waiting = c; COROUTINE_SUSPENDED } }
    fun resumeAll() { while (waiting != null) { val c = waiting!!; waiting = null; c.resume(Unit) } }
}

suspend fun suspending(p: Parker, n: Int): Int {
    val before = twice { n }
    p.park()
    val after = twice { n + before }
    return before + after
}

fun <T> run(p: Parker, block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    p.resumeAll()
    return result!!.getOrThrow()
}

fun box(): String {
    if (plain(4) != 10) return "plain"
    if (looped(4) != 24) return "looped"
    val p = Parker()
    if (run(p) { suspending(p, 3) } != 6 + 18) return "suspending"
    val x = 5
    if (keep { x * 2 } != 10) return "keep"
    if (kept!!() != 10) return "kept after the call"
    return "OK"
}

// A `var` of a type parameter that an object of an inline function captures. The object is not
// copied with each call, so the cell it shares with the expanded body keeps the erased value,
// whatever the type argument is. A suspending argument of such a function is resumed from outside
// the coroutine: later, with an exception, before the suspension returns, and several times in a row.
import kotlin.coroutines.*

interface Cell<T> {
    fun get(): T
    fun set(next: T)
}

fun interface Sink<T> {
    fun put(next: T)
}

inline fun <R> held(initial: R, change: (Cell<R>) -> Unit): R {
    var value = initial
    val cell = object : Cell<R> {
        override fun get(): R = value
        override fun set(next: R) {
            value = next
        }
    }
    change(cell)
    return value
}

inline fun <R> gathered(initial: R, feed: (Sink<R>) -> Unit): R {
    var value = initial
    val sink = Sink<R> { value = it }
    feed(sink)
    return value
}

var pending: Continuation<Int>? = null

suspend fun later(): Int = suspendCoroutine { pending = it }

suspend fun now(n: Int): Int = suspendCoroutine { it.resume(n * 2) }

fun drive(block: suspend () -> String): String {
    var result = ""
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    var answer = 0
    while (pending != null) {
        val next = pending!!
        pending = null
        answer++
        if (answer == 100) {
            next.resumeWithException(IllegalStateException("stop"))
        } else {
            next.resume(answer)
        }
    }
    return result
}

fun box(): String {
    val a = held(5) { it.set(it.get() + 1) }
    val b = held(15L) { }
    val c = held('b') { it.get() }
    val e: Int? = null
    val d = held(e) { it.set(7) }
    val s = held("ab") { it.set(it.get()) }
    val g = gathered(1) { it.put(2) }
    if ("$a $b $c $d $s $g" != "6 15 b 7 ab 2") return "held: $a $b $c $d $s $g"

    val resumed = drive { "" + held(1) { it.set(it.get() + later()) } }
    if (resumed != "2") return "resumed: $resumed"
    val immediate = drive { "" + held(1) { it.set(it.get() + now(6)) } }
    if (immediate != "13") return "immediate: $immediate"
    val looped = drive {
        "" + held(0) {
            var i = 0
            while (i < 3) {
                it.set(it.get() + later())
                i++
            }
        }
    }
    if (looped != "6") return "looped: $looped"
    val gatheredLater = drive { "" + gathered(0) { it.put(later() + 10) } }
    if (gatheredLater != "11") return "gathered: $gatheredLater"
    val failed = drive {
        "" + held(1) {
            try {
                var i = 0
                while (i < 100) {
                    it.set(it.get() + later())
                    i++
                }
            } catch (stop: IllegalStateException) {
                it.set(-it.get())
            }
        }
    }
    return if (failed == "-4951") "OK" else "failed: $failed"
}

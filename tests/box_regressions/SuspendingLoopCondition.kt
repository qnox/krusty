// A loop whose condition suspends: `while (more())` and the `for` over an iterator whose `hasNext`
// suspends (as a channel's does). The coroutine is resumed from outside once per test.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine
import kotlin.coroutines.suspendCoroutine

var pending: Continuation<Boolean>? = null

suspend fun more(): Boolean = suspendCoroutine { pending = it }

class Source {
    private var next = 0
    operator fun iterator(): Source = this
    suspend operator fun hasNext(): Boolean = more()
    operator fun next(): Int = ++next
}

fun answer(value: Boolean) {
    val waiting = pending ?: error("nothing is waiting")
    pending = null
    waiting.resume(value)
}

fun box(): String {
    var counted = 0
    var done = false
    val counting: suspend () -> Unit = {
        while (more()) {
            if (counted == 1) {
                counted += 10
                continue
            }
            counted++
        }
        done = true
    }
    counting.startCoroutine(Continuation(EmptyCoroutineContext) { })
    answer(true)
    answer(true)
    answer(true)
    if (done) return "fail: done early"
    answer(false)
    if (!done) return "fail: not done"
    if (counted != 12) return "fail: counted $counted"

    var sum = 0
    var finished = false
    val summing: suspend () -> Unit = {
        for (value in Source()) sum += value
        finished = true
    }
    summing.startCoroutine(Continuation(EmptyCoroutineContext) { })
    answer(true)
    answer(true)
    answer(true)
    answer(false)
    if (!finished) return "fail: for not finished"
    if (sum != 6) return "fail: sum $sum"
    return "OK"
}

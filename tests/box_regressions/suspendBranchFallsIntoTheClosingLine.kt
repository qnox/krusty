// A suspend function whose branch ends on a suspension point and falls into the closing line:
// the closing line is already in effect from the branch's own return, so the join does not
// write it again, where a branch that ends in an explicit `return` leaves the line mapper on
// that return's line and the join does.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

var log = ""

suspend fun leaf(x: Int): Int {
    log += x
    return x
}

suspend fun await(x: Int) {
    log += x
}

fun condition(x: Int) = x > 0

suspend fun falls(c: Boolean, d: Int) {
    if (c) {
        leaf(d)
    }
}

suspend fun fallsAfterWork(c: Boolean, d: Int) {
    if (c) {
        log += "w"
        leaf(d)
    }
}

suspend fun fallsAfterTwoSuspensions(d: Int) {
    var count = 0
    if (condition(d)) {
        count++
        await(d)
        count = count + d
        await(count)
    }
}

suspend fun returnsEarly(c: Boolean, d: Int) {
    if (c) {
        leaf(d)
        return
    }
}

fun run(body: suspend () -> Unit) {
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    run {
        falls(true, 1)
        falls(false, 2)
        fallsAfterWork(true, 3)
        fallsAfterWork(false, 4)
        fallsAfterTwoSuspensions(5)
        fallsAfterTwoSuspensions(-6)
        returnsEarly(true, 7)
        returnsEarly(false, 8)
    }
    return if (log == "1w3567") "OK" else "wrong: $log"
}

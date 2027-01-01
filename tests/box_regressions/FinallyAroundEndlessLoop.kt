// A `try` body that is an inlined call to a function returning `Nothing` through a `while (true)`
// loop with no `break` never completes normally, so the `finally` region around it has no value to
// carry: the lambda leaves the loop only by throwing.
var released = 0

inline fun forever(action: () -> Unit): Nothing {
    while (true) action()
}

fun run(limit: Int): Int {
    var step = 0
    try {
        forever {
            if (++step == limit) throw IllegalStateException("done")
        }
    } finally {
        released++
    }
}

fun box(): String {
    try {
        run(2)
    } catch (e: IllegalStateException) {
        if (released != 1) return "FAIL released $released"
        return "OK"
    }
    return "FAIL completed"
}

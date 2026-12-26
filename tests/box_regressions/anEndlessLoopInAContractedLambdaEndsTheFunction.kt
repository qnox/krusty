// WITH_STDLIB
// A lambda that the callee invokes in place and that only leaves through `return` ends the
// function: nothing is needed after the call.
fun first(limit: Int): Int {
    var next = 0
    run {
        while (true) {
            if (next < limit) {
                next++
                continue
            }
            return next
        }
    }
}

fun box(): String = if (first(3) == 3) "OK" else "fail"

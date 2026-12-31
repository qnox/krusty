// WITH_STDLIB
// A non-local return out of a lambda inlined into a `try` runs the `finally` in the middle of the
// inlined code: the locals of the inlined function and of the lambda stop ahead of that copy, and
// the function's resume behind it.
inline fun repeatUntil(limit: Int, action: (Int) -> Unit): String {
    var i = 0
    while (i < limit) {
        val cur = i++
        action(cur)
    }
    val last = "end"
    return last
}

class Log {
    var text = ""

    fun finished() {
        text += "f;"
    }
}

fun leaves(log: Log, stop: Int): String {
    try {
        return repeatUntil(3) { n -> if (n == stop) return "stop$n" }
    } finally {
        log.finished()
    }
}

fun box(): String {
    val log = Log()
    val a = leaves(log, 1) + leaves(log, 9)
    return if (a == "stop1end" && log.text == "f;f;") "OK" else "$a ${log.text}"
}

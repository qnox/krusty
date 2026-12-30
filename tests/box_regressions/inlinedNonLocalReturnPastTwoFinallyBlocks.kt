// WITH_STDLIB
// A non-local return out of a lambda inlined into two nested `try` blocks runs both `finally`
// blocks in the middle of the inlined code; the locals of the inlined function resume behind them.
inline fun scan(limit: Int, action: (Int) -> Unit): String {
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

    fun inner() {
        text += "i;"
    }

    fun outer() {
        text += "o;"
    }
}

fun leaves(log: Log, stop: Int): String {
    try {
        try {
            return scan(3) { n -> if (n == stop) return "stop$n" }
        } finally {
            log.inner()
        }
    } finally {
        log.outer()
    }
}

fun box(): String {
    val log = Log()
    val a = leaves(log, 1) + leaves(log, 9)
    return if (a == "stop1end" && log.text == "i;o;i;o;") "OK" else "$a ${log.text}"
}

// WITH_STDLIB
// A `break` or `continue` of the caller's loop out of a lambda inlined into a `try` runs the
// `finally` in the middle of the inlined code, which ends the inlined locals as a return does.
inline fun visit(value: Int, action: (Int) -> Unit) {
    val seen = value
    action(seen)
}
class Log {
    var text = ""

    fun continued() {
        text += "c;"
    }

    fun broke() {
        text += "b;"
    }
}
fun skips(log: Log): Int {
    var total = 0
    var x = 0
    while (x < 4) {
        x++
        try {
            visit(x) { n ->
                if (n == 2) continue
                total += n
            }
        } finally {
            log.continued()
        }
    }
    return total
}
fun stops(log: Log): Int {
    var total = 0
    var x = 0
    while (x < 4) {
        x++
        try {
            visit(x) { n ->
                if (n == 3) break
                total += n
            }
        } finally {
            log.broke()
        }
    }
    return total
}
fun box(): String {
    val log = Log()
    val a = skips(log)
    val b = stops(log)
    return if (a == 8 && b == 3 && log.text == "c;c;c;c;b;b;b;") "OK" else "$a $b ${log.text}"
}

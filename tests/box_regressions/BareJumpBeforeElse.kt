// A `return` followed by the `else` of the enclosing `if`, or by the next entry of a `when`,
// has no value: `else` cannot start an expression.
fun returns(flag: Boolean, log: StringBuilder) {
    if (flag) return else log.append("a")
    val value = if (flag) return else 1
    log.append(value)
    val picked = when (value) {
        1 -> return else -> 2
    }
    log.append(picked)
}

fun jumps(log: StringBuilder) {
    for (i in 1..3) {
        if (i == 2) continue else log.append(i)
    }
    for (i in 1..3) {
        if (i == 2) break else log.append(i)
    }
}

fun box(): String {
    val log = StringBuilder()
    returns(true, log)
    returns(false, log)
    jumps(log)
    if (log.toString() != "a1131") return "FAIL: $log"
    return "OK"
}

// A template operand that a smart cast narrows from a reference or nullable box to a primitive
// reaches `invokedynamic` string concatenation as the box already on hand, not unboxed first.
fun render(exitCode: Int?, memory: Long?, flag: Boolean?, grade: Char?, ratio: Double?): String {
    val parts = StringBuilder()
    if (exitCode != null) parts.append(" (exit_code=$exitCode)")
    if (memory != null) parts.append(" --memory=$memory")
    if (flag != null) parts.append(" flag=$flag")
    if (grade != null) parts.append(" grade=$grade")
    if (ratio != null) parts.append(" ratio=$ratio")
    return parts.toString()
}

fun b(x: Any): String = when (x) {
    is Int -> "i$x"
    is Long -> "l$x"
    is Boolean -> "b$x$x"
    else -> "e$x"
}

fun i(x: Number): String = if (x is Int) "n$x" else "m${x as Long}"

fun j(x: Comparable<*>): String = if (x is Double) "$x-" else "c"

class H(val n: Int?)

fun d(h: H): String = if (h.n != null) "h${h.n}" else ""

fun box(): String {
    val text = render(3, 5L, true, 'a', 1.5)
    if (text != " (exit_code=3) --memory=5 flag=true grade=a ratio=1.5") return "Fail render: $text"
    val none = render(null, null, null, null, null)
    if (none != "") return "Fail none: $none"
    val checks = listOf(
        b(4) to "i4",
        b(7L) to "l7",
        b(true) to "btruetrue",
        b("z") to "ez",
        i(9) to "n9",
        i(11L) to "m11",
        j(2.5) to "2.5-",
        j("x") to "c",
        d(H(6)) to "h6",
        d(H(null)) to "",
    )
    for ((actual, expected) in checks) {
        if (actual != expected) return "Fail: $actual != $expected"
    }
    return "OK"
}

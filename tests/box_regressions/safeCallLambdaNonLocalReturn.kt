inline fun <T, R> T.pipe(block: (T) -> R): R = block(this)

fun check(value: String): String? = if (value == "x") null else value

fun letReturn(value: String): String {
    check(value)?.let { return it }
    return "none"
}

fun runReturn(value: String): String {
    check(value)?.run { return this }
    return "none"
}

fun alsoReturn(value: String): String {
    check(value)?.also { return it }
    return "none"
}

fun letReturnUnit(value: String, out: StringBuilder) {
    check(value)?.let { out.append(it); return }
    out.append("none")
}

fun sourceInlineReturn(value: String): String {
    check(value)?.pipe { return it }
    return "none"
}

fun box(): String {
    val out = StringBuilder()
    letReturnUnit("a", out)
    letReturnUnit("x", out)
    if (out.toString() != "anone") return "fail unit: $out"
    for (f in listOf(::letReturn, ::runReturn, ::alsoReturn, ::sourceInlineReturn)) {
        if (f("O") != "O" || f("x") != "none") return "fail"
    }
    return "OK"
}

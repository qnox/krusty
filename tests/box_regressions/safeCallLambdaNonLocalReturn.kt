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

fun takeIfReturn(value: String): Int {
    check(value)?.takeIf { return it.length }
    return 1
}

fun takeUnlessReturn(value: String): Int {
    check(value)?.takeUnless { return 5 }
    return 1
}

fun takeIfResult(value: String): Int {
    val kept = check(value)?.takeIf { return 5 }
    return if (kept == null) 1 else 2
}

fun box(): String {
    if (takeIfReturn("abc") != 3 || takeIfReturn("x") != 1) return "fail takeIf"
    if (takeUnlessReturn("abc") != 5 || takeUnlessReturn("x") != 1) return "fail takeUnless"
    if (takeIfResult("abc") != 5 || takeIfResult("x") != 1) return "fail takeIf result"
    val out = StringBuilder()
    letReturnUnit("a", out)
    letReturnUnit("x", out)
    if (out.toString() != "anone") return "fail unit: $out"
    for (f in listOf(::letReturn, ::runReturn, ::alsoReturn, ::sourceInlineReturn)) {
        if (f("O") != "O" || f("x") != "none") return "fail"
    }
    return "OK"
}

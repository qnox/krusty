// WITH_STDLIB
// `<`, `<=`, `>` and `>=` between built-in numbers of different widths, including a `Long` loop bound
// against an `Int`, a narrow integer against a wider one, and floating point with `NaN`, where the
// operator is the IEEE comparison and not the total order `compareTo` has.
private fun longAgainstInt(limit: Int): Int {
    var count = 0
    var j = 0L
    while (j <= limit) {
        count++
        j += 3
    }
    return count
}

private fun narrow(b: Byte, s: Short, i: Int, l: Long): String {
    val parts = ArrayList<String>()
    parts.add(if (b < s) "bs" else "-")
    parts.add(if (s >= i) "si" else "-")
    parts.add(if (i > l) "il" else "-")
    parts.add(if (l <= b) "lb" else "-")
    return parts.joinToString("")
}

private fun floating(d: Double, f: Float, i: Int, l: Long): String {
    val parts = ArrayList<String>()
    parts.add(if (d < f) "df<" else "-")
    parts.add(if (d >= f) "df>=" else "-")
    parts.add(if (f > i) "fi>" else "-")
    parts.add(if (d <= l) "dl<=" else "-")
    parts.add(if (i >= d) "id>=" else "-")
    return parts.joinToString(",")
}

fun box(): String {
    if (longAgainstInt(100) != 34) return "FAIL long loop: ${longAgainstInt(100)}"
    if (longAgainstInt(-1) != 0) return "FAIL empty long loop"
    // bs: -5 < 7; si: 7 >= 7; il: 7 > 3e9 is false; lb: 3e9 <= -5 is false.
    val a = narrow(-5, 7, 7, 3_000_000_000L)
    if (a != "bssi--") return "FAIL narrow: $a"
    val nan = Double.NaN
    val f = floating(nan, 1f, 0, 0L)
    if (f != "-,-,fi>,-,-") return "FAIL nan: $f"
    val g = floating(1.5, 2f, 2, 1L)
    if (g != "df<,-,-,-,id>=") return "FAIL ordinary: $g"
    if (!(Long.MIN_VALUE < 0) || !(Int.MAX_VALUE.toLong() + 1 > Int.MAX_VALUE)) return "FAIL extremes"
    val neg = -0.0
    if (!(neg >= 0.0) || neg < 0.0) return "FAIL negative zero"
    return "OK"
}

// WITH_STDLIB
// `&&` and `||` in `if`, `while`, `do/while`, `for` conditions: operands are evaluated left to right
// and only as far as the answer needs, nested and mixed, with constants and negations among them.
val log = StringBuilder()

fun t(name: String): Boolean { log.append(name); return true }
fun f(name: String): Boolean { log.append(name); return false }

fun check(a: Boolean, b: Boolean, c: Boolean): String {
    log.setLength(0)
    val first = if (t("a") && (f("b") || t("c")) && !f("d")) "x" else "y"
    val second = if (f("e") || t("f") && f("g") || t("h")) "x" else "y"
    return "$first$second:$log"
}

fun box(): String {
    val r = check(true, true, true)
    if (r != "xx:abcdefgh") return "order $r"
    log.setLength(0)
    if (f("p") && t("q")) return "and"
    if (t("r") || t("s")) { } else return "or"
    if (log.toString() != "pr") return "short $log"

    var i = 0
    var steps = 0
    while (i < 10 && steps < 5 || i == 0) { i++; steps++ }
    if (i != 5 || steps != 5) return "while $i $steps"

    var n = 0
    do { n++ } while (n < 3 && n != 2)
    if (n != 2) return "do $n"

    var count = 0
    for (k in 0 until 10) if (k % 2 == 0 && k > 2 || k == 1) count++
    if (count != 4) return "for $count"

    val xs = listOf(1, 2, 3, 4)
    var j = 0
    while (j < xs.size && xs[j] < 3) j++
    if (j != 2) return "bounds $j"

    var both = 0
    for (a in 0..1) for (b in 0..1) if ((a == 1 && b == 1) || (a == 0 && b == 0)) both++
    if (both != 2) return "mixed $both"

    val value = (n > 0 && i > 0) || false
    if (!value) return "value"
    if (!(true && true)) return "constants"
    if (false || false) return "const or"
    return "OK"
}

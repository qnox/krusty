// An omitted argument of a spliced inline member takes the declaration's default inside the
// expansion: evaluated after the supplied arguments, over the parameters before it and the
// receiver. A reified member has no ordinary method to fall back on.
// FILE: Lib.kt
var trace = ""
fun note(s: String, n: Int): Int { trace += s; return n }
class Probe(val value: Any?, val base: Int) {
    inline fun <reified T> holds(first: Int, bonus: Int = first + base + note("d", 1)): Int =
        if (value is T) bonus else -bonus
}
class Other
// FILE: Main.kt
fun box(): String {
    val hit = Probe(Other(), 10).holds<Other>(note("ab", 2))
    if (hit != 13) return "fail: hit $hit"
    val miss = Probe(null, 1).holds<Other>(first = 4)
    if (miss != -6) return "fail: miss $miss"
    val given = Probe(Other(), 0).holds<Other>(1, 7)
    if (given != 7) return "fail: given $given"
    return if (trace == "abdd") "OK" else "fail: trace $trace"
}

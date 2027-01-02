// The container of `in` and `!in` is an elvis-level expression, so an infix call or an elvis
// applies to the container, never to the Boolean result of the check.
fun test(x: Int, list: List<Int>?): String {
    val results = StringBuilder()
    if (x in 10 downTo 1 step 2) results.append("a")
    if (x !in 1..10 step 3) results.append("b")
    if (x in 1 until 10) results.append("c")
    if (x in list ?: emptyList()) results.append("d")
    if (x in (1..5)) results.append("e")
    results.append(
        when (x) {
            in 20 downTo 1 step 4 -> "f"
            !in 1..3 step 2 -> "g"
            else -> "h"
        },
    )
    return results.toString()
}

fun box(): String {
    val actual = test(4, listOf(4))
    if (actual != "acdef") return "FAIL: $actual"
    val odd = test(5, null)
    if (odd != "bceg") return "FAIL: $odd"
    return "OK"
}

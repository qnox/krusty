fun sum(a: Int, b: IntArray, c: Int): Int {
    var s = a + c
    for (x in b) s += x
    return s
}

fun check(expected: Int, actual: Int): Int = if (expected == actual) 0 else 1

fun box(): String {
    var failures = 0
    failures += check(7, sum(1, IntArray(4) { it }, 0))
    failures += check(10, sum(2, IntArray(3) { it + 1 }, 2))
    val nested = Array(2) { row -> IntArray(2) { row * 2 + it } }
    failures += check(6, nested.sumOf { it.sum() })
    val labels = listOf("a", Array(2) { "x$it" }.joinToString(), "z")
    if (labels[1] != "x0, x1") return "Fail: ${labels[1]}"
    return if (failures == 0) "OK" else "Fail: $failures"
}

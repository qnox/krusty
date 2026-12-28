// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
// BUILT_IN_PLUGINS
fun shown(error: IllegalArgumentException): String = "${error.message}"

fun contained(n: Int, known: List<Int>): String {
    try {
        require(n in known)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun absent(n: Int, known: List<Int>): String {
    try {
        require(n !in known)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun box(): String {
    val known = listOf(1, 2)
    val actual = listOf(contained(3, known), absent(1, known), contained(2, known))
    val expected = listOf(
        "\nrequire(n in known)\n        | |  |\n        | |  [1, 2]\n        | false\n        3\n",
        "\nrequire(n !in known)\n        | |   |\n        | |   [1, 2]\n        | false\n        1\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("@@")
}

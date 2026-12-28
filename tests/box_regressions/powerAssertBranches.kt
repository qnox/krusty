// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
// BUILT_IN_PLUGINS
fun shown(error: IllegalArgumentException): String = "${error.message}"

fun chosen(n: Int): String {
    try {
        require(if (n > 0) n > 1 else n < -1)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun box(): String {
    val actual = listOf(chosen(1), chosen(0), chosen(2), chosen(-2))
    val expected = listOf(
        "\nrequire(if (n > 0) n > 1 else n < -1)\n            | |    | |\n            | |    | false\n            | |    1\n            | true\n            1\n",
        "\nrequire(if (n > 0) n > 1 else n < -1)\n            | |               | |\n            | |               | false\n            | |               0\n            | false\n            0\n",
        "passed",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("@@")
}

// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
// BUILT_IN_PLUGINS
fun shown(error: IllegalArgumentException): String = "${error.message}"

fun isText(value: Any): String {
    try {
        require(value is String)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun notNumber(value: Any): String {
    try {
        require(value !is Int)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun large(value: Any): String {
    try {
        require((value as Int) > 2)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun longText(value: Any): String {
    try {
        require(value is String && value.length > 2)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun box(): String {
    val actual = listOf(isText(1), notNumber(1), large(1), longText("ab"), isText("ab"))
    val expected = listOf(
        "\nrequire(value is String)\n        |     |\n        |     false\n        1\n",
        "\nrequire(value !is Int)\n        |     |\n        |     false\n        1\n",
        "\nrequire((value as Int) > 2)\n         |             |\n         |             false\n         1\n",
        "\nrequire(value is String && value.length > 2)\n        |     |            |     |      |\n        |     |            |     |      false\n        |     |            |     2\n        |     |            ab\n        |     true\n        ab\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("@@")
}

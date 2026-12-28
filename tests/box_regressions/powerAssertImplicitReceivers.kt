// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
// BUILT_IN_PLUGINS
fun shown(error: IllegalArgumentException): String = "${error.message}"

class Holder(private val count: Int) {
    private fun doubled(): Int = count * 2

    fun positive(): String {
        try {
            require(count > 0)
        } catch (e: IllegalArgumentException) {
            return shown(e)
        }
        return "passed"
    }

    fun large(): String {
        try {
            require(doubled() > 2)
        } catch (e: IllegalArgumentException) {
            return shown(e)
        }
        return "passed"
    }
}

fun box(): String {
    val actual = listOf(Holder(0).positive(), Holder(1).large(), Holder(2).large())
    val expected = listOf(
        "\nrequire(count > 0)\n        |     |\n        |     false\n        0\n",
        "\nrequire(doubled() > 2)\n        |         |\n        |         false\n        2\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("@@")
}

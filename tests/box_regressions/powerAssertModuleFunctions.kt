// WITH_POWER_ASSERT
// FUNCTION: powerAssertFixture.here
// FUNCTION: powerAssertFixture.elsewhere
// WITH_STDLIB
// BUILT_IN_PLUGINS
// FILE: checks.kt
package powerAssertFixture

fun elsewhere(condition: Boolean) {
    if (!condition) throw IllegalStateException("no diagram")
}

fun elsewhere(condition: Boolean, message: () -> String) {
    if (!condition) throw IllegalStateException(message())
}

// FILE: main.kt
package powerAssertFixture

fun here(condition: Boolean) {
    if (!condition) throw IllegalStateException("no diagram")
}

fun here(condition: Boolean, message: () -> String) {
    if (!condition) throw IllegalStateException(message())
}

fun shown(block: () -> Unit): String =
    try {
        block()
        "passed"
    } catch (e: IllegalStateException) {
        "${e.message}"
    }

fun box(): String {
    val a = 1
    val actual = listOf(
        shown { here(a == 2) },
        shown { here(a == 2) { "written" } },
        shown { elsewhere(a == 3) },
        shown { elsewhere(a == 3) { "written" } },
        shown { here(a == 1) },
    )
    val expected = listOf(
        "\nhere(a == 2)\n     | |\n     | false\n     1\n",
        "written\nhere(a == 2) { \"written\" }\n     | |\n     | false\n     1\n",
        "\nelsewhere(a == 3)\n          | |\n          | false\n          1\n",
        "written\nelsewhere(a == 3) { \"written\" }\n          | |\n          | false\n          1\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("§")
}

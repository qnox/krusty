// WITH_POWER_ASSERT
// WITH_STDLIB
// BUILT_IN_PLUGINS
package powerAssertFixture

const val NAMED = "named"

val top = "top property"

var log = ""

fun here(cond: Boolean, msg: String) {
    if (!cond) log = "$log[$msg]"
}

fun elsewhere(cond: Boolean) {}

fun elsewhere(cond: Boolean, msg: String) {
    if (!cond) log = "$log<$msg>"
}

fun next(): Int {
    log = "$log(next)"
    return 7
}

fun make(): () -> String {
    log = "$log(made)"
    return { "made" }
}

fun box(): String {
    val a = 1
    val variable = "variable"
    here(a == 2, "literal")
    here(a == 3, variable)
    here(a == 4, "template $a ${next()}")
    here(a == 5, NAMED)
    here(a == 6, "p" + "q")
    here(a == 7, "x $a" + "y")
    here(a == 8, "x" + "y $a")
    here(a == 9, "x" + a)
    here(a == 10, "x $a" + a)
    here(a == 11, variable.trim())
    here(a == 12, top)
    here(a == 13, msg = "by name")
    here(a == 14 && a > 0, "both paths ${next()}")
    try {
        require(a == 15, make())
    } catch (e: IllegalArgumentException) {
        log = "$log{${e.message}}"
    }
    elsewhere(a == 16)
    here(a == 1, "passing ${next()}")
    val expected =
        "[literal\nhere(a == 2, \"literal\")\n     | |\n     | false\n     1\n]" +
            "[variable\nhere(a == 3, variable)\n     | |\n     | false\n     1\n]" +
            "(next)[template 1 7\nhere(a == 4, \"template \$a \${next()}\")\n     | |\n     | false\n     1\n]" +
            "[named\nhere(a == 5, NAMED)\n     | |\n     | false\n     1\n]" +
            "[pq\nhere(a == 6, \"p\" + \"q\")\n     | |\n     | false\n     1\n]" +
            "[x 1y\nhere(a == 7, \"x \$a\" + \"y\")\n     | |\n     | false\n     1\n]" +
            "[xy 1\nhere(a == 8, \"x\" + \"y \$a\")\n     | |\n     | false\n     1\n]" +
            "[\nhere(a == 9, \"x\" + a)\n     | |\n     | false\n     1\n]" +
            "[\nhere(a == 10, \"x \$a\" + a)\n     | |\n     | false\n     1\n]" +
            "[\nhere(a == 11, variable.trim())\n     | |\n     | false\n     1\n]" +
            "[\nhere(a == 12, top)\n     | |\n     | false\n     1\n]" +
            "[by name\nhere(a == 13, msg = \"by name\")\n     | |\n     | false\n     1\n]" +
            "(next)[both paths 7\nhere(a == 14 && a > 0, \"both paths \${next()}\")\n     | |\n     | false\n     1\n]{\nrequire(a == 15, make())\n        | |\n        | false\n        1\n}" +
            "<\nelsewhere(a == 16)\n          | |\n          | false\n          1\n>" +
            "(next)"
    return if (log == expected) "OK" else "FAIL: " + log
}

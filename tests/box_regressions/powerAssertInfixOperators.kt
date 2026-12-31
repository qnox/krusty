// WITH_POWER_ASSERT
// WITH_STDLIB
// BUILT_IN_PLUGINS
package powerAssertFixture

fun shown(block: () -> Unit): String =
    try {
        block()
        "passed"
    } catch (e: IllegalArgumentException) {
        "${e.message}"
    }

fun box(): String {
    val m = 6
    val l = 6L
    var all = ""
    all += shown { require((m and 3) shl 1 == 9) }
    all += shown { require(m or 1 xor 2 == 9) }
    all += shown { require((l shr 1 ushr 1) == 9L) }
    all += shown { require(m.and(3) == 9) }
    all += shown { require(m.inv() == 9) }
    all += shown { require(-m == 9) }
    all += shown {
        require(
            (m
                and 3) == 9)
    }
    all += shown { require(m < 1 || (m and 1) == 1) }
    all += shown { require(((m > 1) and (m > 7)) == true) }
    val expected =
        "\nrequire((m and 3) shl 1 == 9)\n         | |      |     |\n         | |      |     false\n         | |      4\n         | 2\n         6\n" +
            "\nrequire(m or 1 xor 2 == 9)\n        | |    |     |\n        | |    |     false\n        | |    5\n        | 7\n        6\n" +
            "\nrequire((l shr 1 ushr 1) == 9L)\n         | |     |       |\n         | |     |       false\n         | |     1\n         | 3\n         6\n" +
            "\nrequire(m.and(3) == 9)\n        | |      |\n        | |      false\n        | 2\n        6\n" +
            "\nrequire(m.inv() == 9)\n        | |     |\n        | |     false\n        | -7\n        6\n" +
            "\nrequire(-m == 9)\n        || |\n        || false\n        |6\n        -6\n" +
            "\nrequire(\n    (m\n     |\n     6\n\n        and 3) == 9)\n        |      |\n        |      false\n        2\n" +
            "\nrequire(m < 1 || (m and 1) == 1)\n        | |       | |      |\n        | |       | |      false\n        | |       | 0\n        | |       6\n        | false\n        6\n" +
            "\nrequire(((m > 1) and (m > 7)) == true)\n          | |    |    | |     |\n          | |    |    | |     false\n          | |    |    | false\n          | |    |    6\n          | |    false\n          | true\n          6\n"
    return if (all == expected) "OK" else "FAIL: " + all
}

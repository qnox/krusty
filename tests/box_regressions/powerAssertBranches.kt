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

fun chained(n: Int): String {
    try {
        require(if (n > 5) n < 0 else if (n > 1) n == 0 else n > 0)
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun listed(n: Int, m: Int): String {
    try {
        require(
            when {
                n > 5 && m > 0 -> false
                n > 1 || m > 5 -> n == m
                n == 1 -> m == n
                else -> n < m
            },
        )
    } catch (e: IllegalArgumentException) {
        return shown(e)
    }
    return "passed"
}

fun chains(): String {
    val actual = listOf(chained(9), chained(3), chained(0), chained(1), listed(9, 1), listed(9, 0), listed(3, 1), listed(0, 9), listed(1, 2), listed(1, 1), listed(0, -1), listed(0, 1))
    val expected = listOf(
        "\nrequire(if (n > 5) n < 0 else if (n > 1) n == 0 else n > 0)\n            | |    | |\n            | |    | false\n            | |    9\n            | true\n            9\n",
        "\nrequire(if (n > 5) n < 0 else if (n > 1) n == 0 else n > 0)\n            | |                   | |    | |\n            | |                   | |    | false\n            | |                   | |    3\n            | |                   | true\n            | |                   3\n            | false\n            3\n",
        "\nrequire(if (n > 5) n < 0 else if (n > 1) n == 0 else n > 0)\n            | |                   | |                | |\n            | |                   | |                | false\n            | |                   | |                0\n            | |                   | false\n            | |                   0\n            | false\n            0\n",
        "passed",
        "\nrequire(\n    when {\n        n > 5 && m > 0 -> false\n        | |      | |\n        | |      | true\n        | |      1\n        | true\n        9\n\n        n > 1 || m > 5 -> n == m\n        n == 1 -> m == n\n        else -> n < m\n    },\n)\n",
        "\nrequire(\n    when {\n        n > 5 && m > 0 -> false\n        | |      | |\n        | |      | false\n        | |      0\n        | true\n        9\n\n        n > 1 || m > 5 -> n == m\n        | |               | |  |\n        | |               | |  0\n        | |               | false\n        | |               9\n        | true\n        9\n\n        n == 1 -> m == n\n        else -> n < m\n    },\n)\n",
        "\nrequire(\n    when {\n        n > 5 && m > 0 -> false\n        | |\n        | false\n        3\n\n        n > 1 || m > 5 -> n == m\n        | |               | |  |\n        | |               | |  1\n        | |               | false\n        | |               3\n        | true\n        3\n\n        n == 1 -> m == n\n        else -> n < m\n    },\n)\n",
        "\nrequire(\n    when {\n        n > 5 && m > 0 -> false\n        | |\n        | false\n        0\n\n        n > 1 || m > 5 -> n == m\n        | |      | |      | |  |\n        | |      | |      | |  9\n        | |      | |      | false\n        | |      | |      0\n        | |      | true\n        | |      9\n        | false\n        0\n\n        n == 1 -> m == n\n        else -> n < m\n    },\n)\n",
        "\nrequire(\n    when {\n        n > 5 && m > 0 -> false\n        | |\n        | false\n        1\n\n        n > 1 || m > 5 -> n == m\n        | |      | |\n        | |      | false\n        | |      2\n        | false\n        1\n\n        n == 1 -> m == n\n        | |       | |  |\n        | |       | |  1\n        | |       | false\n        | |       2\n        | true\n        1\n\n        else -> n < m\n    },\n)\n",
        "passed",
        "\nrequire(\n    when {\n        n > 5 && m > 0 -> false\n        | |\n        | false\n        0\n\n        n > 1 || m > 5 -> n == m\n        | |      | |\n        | |      | false\n        | |      -1\n        | false\n        0\n\n        n == 1 -> m == n\n        | |\n        | false\n        0\n\n        else -> n < m\n                | | |\n                | | -1\n                | false\n                0\n\n    },\n)\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("@@")
}

fun box(): String {
    val actual = listOf(chosen(1), chosen(0), chosen(2), chosen(-2))
    val expected = listOf(
        "\nrequire(if (n > 0) n > 1 else n < -1)\n            | |    | |\n            | |    | false\n            | |    1\n            | true\n            1\n",
        "\nrequire(if (n > 0) n > 1 else n < -1)\n            | |               | |\n            | |               | false\n            | |               0\n            | false\n            0\n",
        "passed",
        "passed",
    )
    if (chains() != "OK") return chains()
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("@@")
}

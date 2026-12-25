// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
fun message(block: () -> Unit): String =
    try {
        block()
        "no failure"
    } catch (e: IllegalArgumentException) {
        "${e.message}"
    }

fun identity(x: Int) = x

class Box(val size: Int) {
    override fun toString() = "Box"
}

fun box(): String {
    val a = 1
    val b = 2
    val name: String? = "abc"
    val actual = listOf(
        message { require(a == b) },
        message { require(identity(a) > identity(b)) },
        message { require(a != 1) { "user message" } },
        message { require(!(a == 1)) },
        message { require(Box(3).size == a + b * 2) },
        message { require("x${a}y" == name!!) },
        message { require(b.toString().length == 4) },
        message { require(-a == b) },
        message {
            require(
                a ==
                    b)
        },
        message { require((a != b) == false) },
        message { require((a) /* == */ == b) },
        message { require(a /* + /* nested */ + */ + 1 == 3) },
    )
    val expected = listOf(
        "\nrequire(a == b)\n        | |  |\n        | |  2\n        | false\n        1\n",
        "\nrequire(identity(a) > identity(b))\n        |        |  | |        |\n        |        |  | |        2\n        |        |  | 2\n        |        |  false\n        |        1\n        1\n",
        "user message\nrequire(a != 1) { \"user message\" }\n        | |\n        | false\n        1\n",
        "\nrequire(!(a == 1))\n        | | |\n        | | true\n        | 1\n        false\n",
        "\nrequire(Box(3).size == a + b * 2)\n        |      |    |  | | | |\n        |      |    |  | | | 4\n        |      |    |  | | 2\n        |      |    |  | 5\n        |      |    |  1\n        |      |    false\n        |      3\n        Box\n",
        "\nrequire(\"x\${a}y\" == name!!)\n        |   |    |  |\n        |   |    |  abc\n        |   |    false\n        |   1\n        x1y\n",
        "\nrequire(b.toString().length == 4)\n        | |          |      |\n        | |          |      false\n        | |          1\n        | 2\n        2\n",
        "\nrequire(-a == b)\n        || |  |\n        || |  2\n        || false\n        |1\n        -1\n",
        "\nrequire(\n    a ==\n    | |\n    | false\n    1\n\n        b)\n        |\n        2\n",
        "\nrequire((a != b) == false)\n         | |  |  |\n         | |  |  false\n         | |  2\n         | true\n         1\n",
        "\nrequire((a) /* == */ == b)\n         |           |  |\n         |           |  2\n         |           false\n         1\n",
        "\nrequire(a /* + /* nested */ + */ + 1 == 3)\n        |                        |   |\n        |                        |   false\n        |                        2\n        1\n",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("§")
}

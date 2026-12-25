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

var calls = 0

fun yes(): Boolean {
    calls++
    return true
}

fun no(): Boolean {
    calls++
    return false
}

object Limits {
    val low = 3
}

class Holder(val size: Int) {
    fun own() = this

    fun explicit() = message { require(this.size == 2) }

    fun implicit() = message { require(own().size == size + Limits.low) }
}

fun box(): String {
    val a = 1
    val b = 2
    val actual = listOf(
        message { require(a == 1 && b == 1) },
        message { require(a == 2 && b == 1) },
        message { require(a == 2 || b == 1) },
        message { require(a == 1 || b == 1) },
        message { require(a == 1 && b == 2 && no()) },
        message { require(no() || no() || yes() && no()) },
        message { require((a == 2 || yes()) && b == 1) { "with a message" } },
        Holder(1).explicit(),
        Holder(1).implicit(),
        message { with("abc") { require(length > 5) } },
        "calls: $calls",
    )
    val expected = listOf(
        "\nrequire(a == 1 && b == 1)\n        | |       | |\n        | |       | false\n        | |       2\n        | true\n        1\n",
        "\nrequire(a == 2 && b == 1)\n        | |\n        | false\n        1\n",
        "\nrequire(a == 2 || b == 1)\n        | |       | |\n        | |       | false\n        | |       2\n        | false\n        1\n",
        "no failure",
        "\nrequire(a == 1 && b == 2 && no())\n        | |       | |       |\n        | |       | |       false\n        | |       | true\n        | |       2\n        | true\n        1\n",
        "\nrequire(no() || no() || yes() && no())\n        |       |       |        |\n        |       |       |        false\n        |       |       true\n        |       false\n        false\n",
        "with a message\nrequire((a == 2 || yes()) && b == 1) { \"with a message\" }\n         | |       |         | |\n         | |       |         | false\n         | |       |         2\n         | |       true\n         | false\n         1\n",
        "\nrequire(this.size == 2)\n        |    |    |\n        |    |    false\n        |    1\n        Holder@\n",
        "\nrequire(own().size == size + Limits.low)\n        |     |    |  |    |        |\n        |     |    |  |    |        3\n        |     |    |  |    4\n        |     |    |  1\n        |     |    false\n        |     1\n        Holder@\n",
        "\nrequire(length > 5)\n        |      |\n        |      false\n        3\n",
        "calls: 6",
    )
    val shown = actual.map { it.replace(Regex("@[0-9a-f]+"), "@") }
    return if (shown == expected) "OK" else "FAIL: " + shown.joinToString("@@@")
}

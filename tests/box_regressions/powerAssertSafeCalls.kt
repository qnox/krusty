// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
// BUILT_IN_PLUGINS

class Node(val inner: Node?, val label: String) {
    fun at(index: Int): String = label + index

    override fun toString(): String = "Node($label)"
}

fun shown(block: () -> Unit): String =
    try {
        block()
        "passed"
    } catch (e: IllegalArgumentException) {
        "${e.message}"
    }

fun box(): String {
    val none: Node? = null
    val leaf: Node? = Node(null, "leaf")
    val step = 1
    val actual = listOf(
        shown { require(none?.at(step + 1) != null) },
        shown { require(leaf?.at(step) == "other") },
        shown { require(leaf?.inner?.label != null) },
        shown { require(leaf?.inner != null) },
        shown { require(leaf?.at(step) != null && none?.inner != null) },
        shown { require(leaf?.label != null) },
        shown { require(leaf?.label?.length == 3) },
        shown { require(none?.label?.length == step) },
        shown { require(leaf?.label?.length != 4) },
        shown { require(3 == none?.label?.length) },
        shown { require(4 == leaf?.label?.length && none?.inner?.label?.length != 0) },
    )
    val expected = listOf(
        "\nrequire(none?.at(step + 1) != null)\n        |     |            |\n        |     |            false\n        |     null\n        null\n",
        "\nrequire(leaf?.at(step) == \"other\")\n        |     |        |\n        |     |        false\n        |     leaf1\n        Node(leaf)\n",
        "\nrequire(leaf?.inner?.label != null)\n        |     |      |     |\n        |     |      |     false\n        |     |      null\n        |     null\n        Node(leaf)\n",
        "\nrequire(leaf?.inner != null)\n        |     |     |\n        |     |     false\n        |     null\n        Node(leaf)\n",
        "\nrequire(leaf?.at(step) != null && none?.inner != null)\n        |     |        |          |     |     |\n        |     |        |          |     |     false\n        |     |        |          |     null\n        |     |        |          null\n        |     |        true\n        |     leaf1\n        Node(leaf)\n",
        "passed",
        "\nrequire(leaf?.label?.length == 3)\n        |     |      |      |\n        |     |      |      false\n        |     |      4\n        |     leaf\n        Node(leaf)\n",
        "\nrequire(none?.label?.length == step)\n        |     |      |      |  |\n        |     |      |      |  1\n        |     |      |      false\n        |     |      null\n        |     null\n        null\n",
        "\nrequire(leaf?.label?.length != 4)\n        |     |      |      |\n        |     |      |      false\n        |     |      4\n        |     leaf\n        Node(leaf)\n",
        "\nrequire(3 == none?.label?.length)\n          |  |     |      |\n          |  |     |      null\n          |  |     null\n          |  null\n          false\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("§")
}

// WITH_POWER_ASSERT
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
    )
    val expected = listOf(
        "\nrequire(none?.at(step + 1) != null)\n        |     |            |\n        |     |            false\n        |     null\n        null\n",
        "\nrequire(leaf?.at(step) == \"other\")\n        |     |        |\n        |     |        false\n        |     leaf1\n        Node(leaf)\n",
        "\nrequire(leaf?.inner?.label != null)\n        |     |      |     |\n        |     |      |     false\n        |     |      null\n        |     null\n        Node(leaf)\n",
        "\nrequire(leaf?.inner != null)\n        |     |     |\n        |     |     false\n        |     null\n        Node(leaf)\n",
        "\nrequire(leaf?.at(step) != null && none?.inner != null)\n        |     |        |          |     |     |\n        |     |        |          |     |     false\n        |     |        |          |     null\n        |     |        |          null\n        |     |        true\n        |     leaf1\n        Node(leaf)\n",
        "passed",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("§")
}

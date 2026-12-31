// WITH_POWER_ASSERT
// WITH_STDLIB
// BUILT_IN_PLUGINS
fun widened(x: Int): String {
    try {
        require(x.toLong() == 9L)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun same(x: Int): String {
    try {
        require(x.toInt() == 9)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun chained(x: Int): String {
    try {
        require(x.toLong().toInt() + 1 == 9)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun inverted(x: Int): String {
    try {
        require(x.toLong().inv() == 9L)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun box(): String {
    val widenedMessage = widened(20)
    if (widenedMessage != "\nrequire(x.toLong() == 9L)\n        | |        |\n        | |        false\n        | 20\n        20\n") return "widened: $widenedMessage"
    val sameMessage = same(20)
    if (sameMessage != "\nrequire(x.toInt() == 9)\n        | |       |\n        | |       false\n        | 20\n        20\n") return "same: $sameMessage"
    val chainedMessage = chained(20)
    if (chainedMessage != "\nrequire(x.toLong().toInt() + 1 == 9)\n        | |        |       |   |\n        | |        |       |   false\n        | |        |       21\n        | |        20\n        | 20\n        20\n") return "chained: $chainedMessage"
    val invertedMessage = inverted(20)
    if (invertedMessage != "\nrequire(x.toLong().inv() == 9L)\n        | |        |     |\n        | |        |     false\n        | |        -21\n        | 20\n        20\n") return "inverted: $invertedMessage"
    return "OK"
}

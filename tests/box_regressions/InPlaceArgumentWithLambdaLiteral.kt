// WITH_STDLIB

fun fails(block: () -> Unit): String? =
    try {
        block()
        null
    } catch (e: IllegalStateException) {
        e.message
    }

fun joined(items: List<String>, limit: Int): Int {
    if (limit > 0) error("bad ${items.joinToString { it.uppercase() }}")
    return limit
}

fun joinedWithCapture(items: List<String>, suffix: String, limit: Int): Int {
    if (limit > 0) error(items.joinToString { it + suffix })
    return limit
}

fun joinedWithSeparator(items: List<String>, limit: Int): Int {
    if (limit > 0) error(items.joinToString(separator = "|") { it.reversed() })
    return limit
}

fun sortedNames(items: List<String>, limit: Int): Int {
    if (limit > 0) error(items.sortedBy { it.length }.toString())
    return limit
}

fun box(): String {
    if (joined(emptyList(), 0) != 0) return "none"
    if (fails { joined(listOf("a", "b"), 1) } != "bad A, B") return "joined"
    if (fails { joinedWithCapture(listOf("a", "b"), "!", 1) } != "a!, b!") return "capture"
    if (fails { joinedWithSeparator(listOf("ab", "cd"), 1) } != "ba|dc") return "separator"
    if (fails { sortedNames(listOf("bb", "a"), 1) } != "[a, bb]") return "sorted"
    return "OK"
}

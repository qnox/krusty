fun describe(list: List<Int>): String {
    if (list !is MutableList<Int>) return "read-only"
    list.add(2)
    return "grew to ${list.size}"
}

fun box(): String =
    describe(setOf(1).toList()) + "; " + describe(mutableListOf(1).toList()) + "; " + describe(listOf(1).toList())

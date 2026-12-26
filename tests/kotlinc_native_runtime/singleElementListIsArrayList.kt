fun describe(list: List<Int>): String {
    if (list !is MutableList<Int>) return "read-only"
    list.add(2)
    return "grew to ${list.size}"
}

fun box(): String = describe(listOf(1)) + "; " + describe(setOf(1).toList())

fun refuses(list: MutableList<Int>, write: (MutableList<Int>) -> Unit): Boolean =
    try {
        write(list)
        false
    } catch (e: UnsupportedOperationException) {
        true
    }

fun written(list: List<Int>, setIsRefused: Boolean): String {
    if (list !is MutableList<Int>) return "read-only"
    val before = list.toString()
    val writes = listOf<Pair<String, (MutableList<Int>) -> Unit>>(
        "add" to { it.add(9) },
        "add at" to { it.add(0, 9) },
        "addAll" to { it.addAll(listOf(8, 9)) },
        "addAll at" to { it.addAll(0, listOf(8, 9)) },
        "set" to { it[0] = 9 },
        "remove" to { it.remove(1) },
        "removeAt" to { it.removeAt(0) },
        "removeAll" to { it.removeAll(listOf(1)) },
        "retainAll" to { it.retainAll(listOf(0)) },
        "clear" to { it.clear() },
        "subList clear" to { it.subList(0, 1).clear() },
    )
    // The JVM's `listOf(a, b, c)` is `Arrays.asList`, whose `set` writes; its one-element list
    // refuses `set` too.
        .filter { (name, _) -> setIsRefused || name != "set" }
    val allowed = writes.filter { (_, write) -> !refuses(list, write) }.map { it.first }
    return when {
        allowed.isNotEmpty() -> "wrote through $allowed"
        list.toString() != before -> "changed to $list"
        else -> "refused"
    }
}

fun box(): String {
    val several = written(listOf(1, 2, 3), setIsRefused = false)
    val one = written(listOf(1), setIsRefused = true)
    return if (several == one) several else "several: $several; one: $one"
}

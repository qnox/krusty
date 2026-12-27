class Box<E> {
    val items = mutableListOf<E>()
    fun put(item: E) {
        items.add(item)
    }
}

fun <A, B> pair(first: A, second: B): Pair<A, B> = Pair(first, second)

fun box(): String {
    val actions = mutableListOf<Pair<String, (MutableList<Int>) -> Unit>>()
    actions.add("clear" to { it.clear() })
    val box = Box<Pair<String, (MutableList<Int>) -> Unit>>()
    box.put("clear" to { it.clear() })
    box.put(pair("clear") { it.clear() })
    for ((name, action) in actions + box.items) {
        val list = mutableListOf(1, 2)
        action(list)
        if (name != "clear" || list.isNotEmpty()) return "FAIL $name $list"
    }
    return "OK"
}

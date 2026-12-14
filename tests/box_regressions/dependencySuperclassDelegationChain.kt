private class ArrayIterator(private val items: Array<String>) : Iterator<String> {
    private var index = 0
    override fun hasNext(): Boolean = index < items.size
    override fun next(): String = items[index++]
}

private class ArrayListView(private val items: Array<String>) : AbstractList<String>() {
    override val size: Int get() = items.size
    override fun get(index: Int): String = items[index]
}

private class ArraySetView(private val items: Array<String>) : AbstractSet<String>() {
    override val size: Int get() = items.size
    override fun iterator(): Iterator<String> = ArrayIterator(items)
}

private fun checkList(list: List<String>, collection: Collection<String>): String? {
    if (list.size != 3) return "list size ${list.size}"
    if (list[0] != "a" || list[2] != "c") return "list get"
    if (list.indexOf("b") != 1) return "list indexOf"
    if (!collection.contains("b") || collection.contains("z")) return "list contains"
    if (collection.isEmpty()) return "list empty"
    return null
}

private fun checkSet(set: Set<String>, collection: Collection<String>): String? {
    if (set.size != 2) return "set size ${set.size}"
    if (!set.contains("x") || set.contains("q")) return "set contains"
    if (!collection.contains("y") || collection.isEmpty()) return "set collection"
    return null
}

fun box(): String {
    val listView = ArrayListView(arrayOf("a", "b", "c"))
    if (listView.size != 3 || listView[1] != "b" || listView.indexOf("c") != 2) return "direct list"
    if (!listView.contains("a") || listView.isEmpty()) return "direct list coll"
    checkList(listView, listView)?.let { return it }

    val setView = ArraySetView(arrayOf("x", "y"))
    if (setView.size != 2 || !setView.contains("x") || setView.isEmpty()) return "direct set"
    checkSet(setView, setView)?.let { return it }

    val emptyListView = ArrayListView(arrayOf())
    val emptySetView = ArraySetView(arrayOf())
    if (!emptyListView.isEmpty() || !emptySetView.isEmpty()) return "not empty"

    return "OK"
}

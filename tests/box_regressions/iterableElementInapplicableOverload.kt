class Item : Iterable<Item> {
    override fun iterator(): Iterator<Item> = listOf(this).iterator()
}

fun <T> List<T>.choose(element: T, marker: Int = size): String =
    if (marker == size && element is Set<*>) "OK" else "wrong element"

fun <T> List<T>.choose(element: Iterable<T>, marker: Int): String =
    "wrong overload: ${element.count()} / $marker"

fun box(): String {
    val item = Item()
    return listOf(item).choose(element = setOf(item))
}

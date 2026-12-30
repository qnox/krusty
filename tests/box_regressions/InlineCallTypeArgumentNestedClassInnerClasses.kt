// kotlinc maps every checked type argument of an inline call, `@InlineOnly` callees included, so a
// nested class that is only a type argument (`takeIf` at `List<Holder.Item>`) still gets its
// `InnerClasses` row in the caller.
class Generator {
    fun render(count: Int): String? {
        val items = Holder.make(count)
        return items
            .takeIf { it.isNotEmpty() }
            ?.let { Holder.join(it) }
    }
}

private object Holder {
    fun make(count: Int): List<Item> = List(count) { Item(it) }

    fun join(items: List<Item>): String = items.joinToString(",") { it.value.toString() }

    data class Item(val value: Int)
}

fun box(): String {
    if (Generator().render(0) != null) return "empty"
    val rendered = Generator().render(3)
    return if (rendered == "0,1,2") "OK" else "rendered: $rendered"
}

open class Item(val text: String) {
    override fun toString() = text
}

class Items(private val content: Map<String, Item>) : Map<String, Item> by content

fun box(): String {
    val items = Items(mapOf("a" to Item("x")))
    val found = items["a"] ?: return "FAIL ${items["a"]}"
    if (items["b"] != null) return "FAIL ${items["b"]}"
    return if ("$found ${items["a"]}" == "x x") "OK" else "FAIL"
}

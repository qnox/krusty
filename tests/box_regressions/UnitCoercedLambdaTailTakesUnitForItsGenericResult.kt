// The last call of a lambda whose result is coerced to `Unit` fixes its own result formal to
// `Unit` when only lambda results constrain it: the inner lambda's value is dropped inside the
// inlined body, not after it.
inline fun <T> wrap(block: () -> T): T = block()

fun <T> plain(block: () -> T): T = block()

fun unitTail(items: MutableList<String>, item: String) {
    val removeOne: () -> Unit = { wrap { items.remove(item) } }
    val removeTwice: () -> Unit = { wrap { wrap { items.remove(item) } } }
    val notInlined: () -> Unit = { plain { items.remove(item) } }
    removeOne()
    removeTwice()
    notInlined()
}

fun box(): String {
    val items = mutableListOf("a", "a", "a", "b")
    unitTail(items, "a")
    return if (items == listOf("b")) "OK" else "Fail: $items"
}

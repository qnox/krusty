// WITH_STDLIB

fun collect(items: List<Any>, out: MutableList<String>) {
    items.forEachIndexed { index, item ->
        val text = item as? String ?: return@forEachIndexed
        val size = text.length
        out.add(text + index + size)
    }
}

fun skipOne(items: List<Any>) {
    items.forEach { item ->
        if (item == 1) return@forEach
        println(item)
    }
}

fun box(): String {
    val out = mutableListOf<String>()
    collect(listOf("a", 1, "bc"), out)
    skipOne(emptyList())
    return if (out == listOf("a01", "bc22")) "OK" else out.toString()
}

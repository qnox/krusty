// WITH_STDLIB

fun lengths(items: List<Any>): List<String> = items.mapNotNull { item ->
    if (item == 1) return@mapNotNull null
    val size = item.toString().length
    item.toString() + size
}

fun box(): String {
    val result = lengths(listOf("ab", 1, "c")).joinToString(",")
    return if (result == "ab2,c1") "OK" else result
}

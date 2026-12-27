fun <T> allOf(items: Collection<T>, test: (T) -> Boolean): Boolean = items.all(test)

fun <T> anyOf(items: Iterable<T>, test: (T) -> Boolean): Boolean = items.any(test)

fun <T, R> firstOf(items: Collection<T>, transform: (T) -> R): R = transform(items.first())

fun box(): String {
    val words = listOf("ab", "cde")
    if (!allOf(words) { it.length > 1 }) return "fail: allOf"
    if (allOf(words) { it.length > 2 }) return "fail: allOf negative"
    if (!anyOf(words) { it.length == 3 }) return "fail: anyOf"
    if (firstOf(words) { it.length } != 2) return "fail: firstOf"
    val sizes = listOf(listOf(1), listOf(1, 2))
    if (!allOf(sizes) { it.size > 0 }) return "fail: nested"
    return "OK"
}

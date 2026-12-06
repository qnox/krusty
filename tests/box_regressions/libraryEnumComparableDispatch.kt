// WITH_STDLIB

private fun <T : Comparable<T>> isBefore(a: T, b: T): Boolean = a.compareTo(b) < 0

fun box(): String {
    val first = CharCategory.UPPERCASE_LETTER
    val second = CharCategory.LOWERCASE_LETTER
    return if (isBefore(first, second)) "OK" else "wrong order"
}

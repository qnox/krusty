// A source `try`/`catch` in the lambda: the handler must catch on the throwing element only.

fun parsed(values: List<String>): List<Int> =
    values.map { text ->
        try {
            text.toInt()
        } catch (e: NumberFormatException) {
            -1
        }
    }

fun box(): String {
    val result = parsed(listOf("7", "seven", "9"))
    return if (result == listOf(7, -1, 9)) "OK" else "fail: $result"
}

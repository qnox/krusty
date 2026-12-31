// WITH_STDLIB

fun count(vararg parts: String): Int = parts.size

fun sameLine(xs: List<String>): Int = count(*xs.toTypedArray())

fun ownLine(xs: List<String>): Int =
    count(
        *xs.toTypedArray(),
    )

fun box(): String {
    val xs = listOf("a", "b", "c")
    return if (sameLine(xs) == 3 && ownLine(xs) == 3) "OK" else "fail"
}

// WITH_STDLIB
// A generic local function calls itself with its own type parameter, as a plain call and as an
// extension on a receiver that is itself a call with an implicit receiver.
fun <T> separated(items: List<T>, separator: String): String {
    fun <R> List<R>.joinFrom(depth: Int): String =
        if (isEmpty()) "" else first().toString() + (if (size > 1) separator else "") +
            drop(1).joinFrom(depth + 1)
    return items.joinFrom(0)
}

fun counted(items: List<String>): String {
    fun <R> count(values: List<R>, depth: Int): String =
        if (values.isEmpty()) "$depth" else count(values.drop(1), depth + 1)
    return count(items, 0)
}

fun sized(items: List<String>): String {
    fun List<String>.size(depth: Int): String = "$size:$depth"
    fun List<String>.walk(depth: Int): String =
        if (isEmpty()) size(depth) else first() + drop(1).walk(depth + 1)
    return items.walk(0)
}

fun box(): String {
    if (separated(listOf("a", "b", "c"), "-") != "a-b-c") return "separated: ${separated(listOf("a", "b", "c"), "-")}"
    if (separated(listOf(1, 2), "+") != "1+2") return "separated ints"
    if (counted(listOf("x", "y", "z")) != "3") return "counted: ${counted(listOf("x", "y", "z"))}"
    if (sized(listOf("p", "q")) != "pq0:2") return "sized: ${sized(listOf("p", "q"))}"
    return "OK"
}

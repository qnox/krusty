// A parameter with a default between a vararg and the trailing lambda is omitted: the positional
// arguments are the vararg's elements, so the element type is inferred from them, and the lambda
// binds to the last parameter. The call sits in an expression body with an inferred result.
fun <T> collect(vararg items: T, label: String = "x", build: (List<T>) -> String): String =
    label + build(items.toList())

fun joined() = collect(1, 2) { it.joinToString() }
fun labeled() = collect("a", label = "y") { it.joinToString("") }

fun box(): String {
    val results = listOf(joined(), labeled())
    return if (results == listOf("x1, 2", "ya")) "OK" else "fail: $results"
}

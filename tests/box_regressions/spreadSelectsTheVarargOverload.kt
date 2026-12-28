// WITH_STDLIB

// `listOf`, `setOf` and `sequenceOf` also declare a one-element overload. A spread argument can
// only reach the vararg one, so an inferred result is the array's elements, never the array.

fun <T> pick(element: T): String = "element"
fun <T> pick(vararg elements: T): String = "vararg"

fun constructed() = listOf(*Array(2) { it })
fun stored(values: Array<Int>) = setOf(*values)
fun lazily(values: Array<String>) = sequenceOf(*values)
fun picked(values: Array<Int>) = pick(*values)

val initialized = listOf(*arrayOf("a"))

fun box(): String {
    val first: List<Int> = constructed()
    if (first != listOf(0, 1)) return "fail constructed: $first"
    val second: Set<Int> = stored(arrayOf(1, 1, 2))
    if (second.size != 2) return "fail stored: $second"
    if (lazily(arrayOf("x", "y")).count() != 2) return "fail sequence"
    if (picked(arrayOf(1)) != "vararg") return "fail picked"
    val third: List<String> = initialized
    if (third != listOf("a")) return "fail initialized: $third"
    return "OK"
}

// TARGET_BACKEND: JVM
// WITH_STDLIB

// Java declares `of(E)` beside `of(E...)`. A spread argument can only reach the vararg one, so an
// inferred result is the array's elements, never the array.

fun constructed() = java.util.List.of(*arrayOf("a", "b"))
fun stored(values: Array<String>) = java.util.stream.Stream.of(*values)

val initialized = java.util.Set.of(*arrayOf("s"))

fun box(): String {
    val first: List<String> = constructed()
    if (first != listOf("a", "b")) return "fail list: $first"
    if (stored(arrayOf("x", "y")).count() != 2L) return "fail stream"
    if (initialized != setOf("s")) return "fail set: $initialized"
    return "OK"
}

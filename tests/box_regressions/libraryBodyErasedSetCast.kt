// A library function's body creates a generic set through an inline factory applied to its own
// type parameter (`subtract`'s `toMutableSet()`), so the prepared copy types the instance with the
// erasure of that parameter, and the body returns it as the supertype the declaration names.
fun box(): String {
    val words = listOf("a", "bb", "a", "ccc", "bb", "a")
    val rest = words subtract listOf("a")
    if (rest != setOf("bb", "ccc")) return "Fail subtract: $rest"
    val others = words subtract listOf("bb", "ccc")
    if (others != setOf("a")) return "Fail subtract twice: $others"
    return "OK"
}

// A library function's body creates a generic map through an inline factory applied to its own
// type parameters (`eachCount`'s `mutableMapOf<K, Int>()`), so the prepared copy types the instance
// with the erasure of those parameters, and the body returns it as the supertype the declaration
// names. The caller then reads it at its own type arguments.
fun box(): String {
    val words = listOf("a", "bb", "a", "ccc", "bb", "a")
    val counts = words.groupingBy { it }.eachCount()
    if (counts != mapOf("a" to 3, "bb" to 2, "ccc" to 1)) return "Fail eachCount: $counts"
    val lengths = words.groupingBy { it.length }.eachCount()
    if (lengths[1] != 3 || lengths[3] != 1) return "Fail eachCount by length: $lengths"
    return "OK"
}

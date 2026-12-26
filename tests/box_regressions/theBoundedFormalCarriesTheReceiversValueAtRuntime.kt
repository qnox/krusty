// The runtime contract: the inferred `R` really carries the receiver's value, so the bound edge
// selected the callee kotlinc selects rather than merely type-checking.
// FILE: Box.kt
fun pick(xs: List<String>): Set<String> =
    runCatching { xs.toSet() }.getOrElse { emptySet() }
fun box(): String {
    val got = pick(listOf("a", "b"))
    val joined = got.sorted().joinToString(",")
    return if (joined == "a,b") "OK" else joined
}

// The runtime contract: the starred receiver really reaches `filterNotNull`, so the selected
// callee is the one kotlinc selects rather than merely a type that checks.
// FILE: Star.kt
fun drop(xs: List<*>): List<Any> = xs.filterNotNull()
fun box(): String {
    val got = drop(listOf("a", null, "b"))
    val joined = got.joinToString(",")
    return if (joined == "a,b") "OK" else joined
}

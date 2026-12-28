class Holder(val callback: (String) -> Int, val extension: String.() -> Int, val suspending: suspend () -> Int) {
    fun joinWithString(first: Boolean): List<Any> {
        val explicit: Any = if (first) callback else "x"
        val inferredIf = if (first) callback else "x"
        val inferredElvis = callback ?: "x"
        val extensionJoin = if (first) extension else "x"
        val suspendJoin = if (first) suspending else "x"
        return listOf(explicit, inferredIf, inferredElvis, extensionJoin, suspendJoin)
    }
}

// Three arms whose types share only `Any` with the function type (`String` and `Int` meet in an
// intersection) are an inferred return type.
fun threeArms(n: Int, x: (Int) -> Int) = when (n) { 1 -> x; 2 -> "a"; else -> 4L }

fun box(): String {
    if (threeArms(2, { it }) != "a") return "FAIL three arms string"
    if (threeArms(3, { it }) != 4L) return "FAIL three arms long"
    if (threeArms(1, { it + 1 }) !is Function1<*, *>) return "FAIL three arms function"

    val holder = Holder({ it.length }, { length }, { 1 })
    val functions = holder.joinWithString(true)
    if (functions.any { it is String }) return "FAIL function branch"
    val strings = holder.joinWithString(false)
    if (strings.filterIsInstance<String>().size != 4) return "FAIL string branch ${strings.size}"
    if (strings[2] is String) return "FAIL elvis kept the function"
    return "OK"
}

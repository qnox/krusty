// The enclosing type is an ordinary lower constraint on the fresh variable, so it joins with the
// call's other evidence (`V' := Any?` from `V` and `String`) rather than being ignored, which left
// `String` alone and rejected the `V` argument.

class Twin<A>(val left: A, val right: A) {
fun mixed(): Any? {
val made = Twin(left, "s")
return made.right
}
}
fun <V> joined(first: V, second: V, depth: Int): List<V> {
if (depth == 0) return listOf(first, second)
val widened = joined(first, "s", depth - 1)
if (widened.last() != "s") return emptyList()
val same = joined(first, second, depth - 1)
return same
}
fun box(): String {
if (Twin(1, 2).mixed() != "s") return "constructor"
if (joined("a", "b", 2) != listOf("a", "b")) return "function"
return "OK"
}

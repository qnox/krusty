// A BOUNDED type parameter erases to its bound (`Comparable`), not to `Object`. kotlinc emits the
// same `checkcast kotlin/UInt; unbox-impl` after the call.

fun <T : Comparable<T>> pick(a: T, b: T): T = if (a >= b) a else b
fun box(): String {
val u: UInt = 5u
return if (pick(u, 3u) == u) "OK" else "bad"
}

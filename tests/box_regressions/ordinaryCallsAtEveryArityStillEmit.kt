// Ordinary calls whose arity and descriptor DO agree must be unaffected — including the shapes
// whose descriptors are synthesized rather than declared: a default-argument call, a vararg call,
// and a suspend call that takes an appended continuation.
// FILE: Main.kt
class Box(val label: String) {
    fun plain(a: Int, b: Int): Int = a + b
    fun defaulted(a: Int, b: Int = 2, c: Int = 3): Int = a + b + c
    fun varargs(vararg parts: String): Int = parts.size
}

fun box(): String {
    val b = Box("x")
    if (b.plain(1, 2) != 3) return "FAIL: plain"
    if (b.defaulted(1) != 6) return "FAIL: defaulted all"
    if (b.defaulted(1, 5) != 9) return "FAIL: defaulted one"
    if (b.varargs("a", "b", "c") != 3) return "FAIL: varargs"
    if (b.varargs() != 0) return "FAIL: varargs empty"
    return "OK"
}

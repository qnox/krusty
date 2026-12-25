fun <T> idF(): (T) -> T = { it }

class Req<P, out R>(val p: P, val f: (P) -> R) {
    fun result(): R = f(p)
}

class Many<P, out R>(val p: P, val f: (P) -> R, val g: (P) -> R) {
    fun result(): R = g(p)
}

class Both<B, D, out R>(val b: B, val d: D, val f: (B) -> R, val g: (D) -> R) {
    fun second(): R = g(d)
}

fun box(): String {
    // An expected type that fixes the result variable, with a producer for the function argument.
    val a: Req<*, String> = Req("a", idF())
    val b: Req<String, Any> = Req("b", idF())
    // Two producers on one variable, with and without an expected type.
    val c: Many<*, String> = Many("c", idF(), idF())
    val d: Many<Int, Number> = Many(1, idF(), idF())
    val joined = Both("s", 1, idF(), idF())
    // Nested in a call whose expected type fixes the variable.
    val list: List<Req<*, String>> = listOf(Req("x", idF()), Req("y", idF()))
    // A producer beside a lambda on one variable.
    val mixed: Both<String, Int, Any> = Both("s", 1, { x: String -> x }, idF())
    val reversed = Both("s", 1, idF(), { y: Int -> y })
    if (joined.second().toString() != "1") return "joined"
    if (mixed.second() != 1 || reversed.second() != 1) return "mixed"
    val text = a.result() + b.result() + c.result() + d.result() + list[1].result()
    return if (text == "abc1y") "OK" else text
}

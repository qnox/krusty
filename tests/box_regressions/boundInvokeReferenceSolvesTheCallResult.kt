// `value::invoke` on a function-typed value keeps its own function shape while the enclosing
// generic call is open, so the call's result type is solved from it instead of staying a bare
// type variable.
fun <T, R> ap(t: T, f: (T) -> R): R = f(t)

fun <T, R> twice(t: T, f: (T) -> R, g: (R) -> R): R = g(f(t))

fun plusOne(q: (Int) -> Int): Int {
    val u = ap(1, q::invoke)
    return u + 1
}

fun length(q: (Int) -> String): Int = ap(2, q::invoke).length

fun chained(q: (Int) -> Int): Int = twice(3, q::invoke, q::invoke)

fun box(): String {
    if (plusOne { it * 10 } != 11) return "plusOne"
    if (length { "x".repeat(it) } != 2) return "length"
    if (chained { it + 1 } != 5) return "chained"
    return "OK"
}

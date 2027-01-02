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

// An expectation fixed by the enclosing declaration still decides the reference's Unit coercion.
fun <T> discards(q: (T) -> Int): (T) -> Unit {
    val r: (T) -> Unit = q::invoke
    return r
}

fun discardsResult(q: () -> Int): () -> Unit = q::invoke

fun box(): String {
    if (plusOne { it * 10 } != 11) return "plusOne"
    if (length { "x".repeat(it) } != 2) return "length"
    if (chained { it + 1 } != 5) return "chained"
    if (discards<Int> { it + 1 }(1) != Unit) return "discards"
    if (discardsResult { 1 }() != Unit) return "adapted"
    return "OK"
}

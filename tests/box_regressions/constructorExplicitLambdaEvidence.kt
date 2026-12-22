class Pair2<A, out R>(val a: A, val f: (A) -> R) {
    fun r(): R = f(a)
}

class WithReceiver<T>(val f: String.(Int) -> T) {
    fun r(): T = "ab".f(1)
}

class Two<B, D, out R>(val b: B, val d: D, val f: (B) -> R, val g: (D) -> R) {
    fun second(): R = g(d)
}

fun widen(value: Any): Any = value

fun <T> identityFunction(): (T) -> T = { it }

fun box(): String {
    // A lambda that writes its parameter types is `(Int) -> String` evidence for the constructor.
    val named: String = Pair2(1, { it: Int -> it.toString() }).r()
    if (named != "1") return "named"

    // Two lambdas on one result variable join to their common supertype, never the declared `Any?` bound.
    val joined: Any = Two("s", 1, { x: String -> widen(x) }, { y: Int -> widen(y) }).second()
    if (joined != 1) return "joined"

    // A producer and a lambda on one variable: the lambda's result is evidence the producer's
    // result must not pre-empt.
    val mixed: Any = Two("s", 1, { x: String -> x }, identityFunction()).second()
    if (mixed != 1) return "mixed"

    // Two producers on one variable: neither producer's provisional result may bind it or the
    // other producer's expectation; the variable is their common supertype.
    val both: Any = Two("s", 1, identityFunction(), identityFunction()).second()
    if (both != 1) return "both"

    // The written value-parameter type does not supply the extension receiver: `length` still
    // resolves against the expected `String`.
    val receiver: Int = WithReceiver<Int>({ x: Int -> length + x }).r()
    if (receiver != 3) return "receiver"
    return "OK"
}

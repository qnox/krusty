fun <T> identityFunction(): (T) -> T = { it }

fun <B, D, R> both(b: B, d: D, f: (B) -> R, g: (D) -> R): R = g(d)

fun box(): String {
    // `R` is a lower bound of the lambda's `String` and of the producer's `Int`, so it is their
    // common supertype rather than whichever argument was solved first.
    val joined = both("s", 1, { x: String -> x }, identityFunction())
    if (joined.toString() != "1") return "joined"
    val first = both("s", 1, identityFunction(), { x: Int -> x })
    if (first.toString() != "1") return "first"
    return "OK"
}

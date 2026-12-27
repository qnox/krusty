// A local initialized by a `&&`/`||` that starts on a line other than the declaration's gets no
// line entry of its own at the store: kotlinc's short circuit carries no start offset to mark, so
// the line table moves from the last operand straight to the declaration's line.
fun either(s: Int): Boolean {
    val x =
        s == 1 ||
            s == 2
    return x
}

fun both(s: Int): Boolean {
    val x =
        (s > 0 && s < 5) ||
            s == 9 ||
            s == 10
    return x
}

fun flag(s: Int, t: Boolean): Boolean {
    val x =
        t &&
            s == 2
    return x
}

fun box(): String {
    if (!either(2) || either(3)) return "either"
    if (!both(9) || both(7)) return "both"
    if (!flag(2, true) || flag(2, false)) return "flag"
    return "OK"
}

// `&&` and `||` whose operands compare the results of inlined calls. kotlinc marks an operand's line
// once its value is computed, which is before the instruction that compares two Longs.
fun both(x: Double): Boolean {
    return x != 1.0 && x.toRawBits() == (-0.0).toRawBits()
}

fun constantFirst(x: Double): Boolean {
    return x != 1.0 && 0L == x.toRawBits()
}

fun either(x: Double): Boolean {
    return x == 1.0 || x.toRawBits() == (-0.0).toRawBits()
}

fun ordered(x: Double): Boolean {
    return x != 1.0 && x.toRawBits() < (-0.0).toRawBits()
}

fun inlineFirst(x: Double): Boolean {
    return x.toRawBits() == (-0.0).toRawBits() && x == 0.0
}

fun negated(x: Double, enabled: Boolean): Boolean {
    return enabled && !(x.toRawBits() == (-0.0).toRawBits())
}

fun box(): String {
    if (!both(-0.0) || both(0.0) || both(1.0)) return "both"
    if (!constantFirst(0.0) || constantFirst(-0.0)) return "constantFirst"
    if (!either(1.0) || !either(-0.0) || either(0.0)) return "either"
    if (ordered(-0.0) || ordered(2.0) || ordered(1.0)) return "ordered"
    if (!inlineFirst(-0.0) || inlineFirst(0.0)) return "inlineFirst"
    if (!negated(0.0, true) || negated(-0.0, true) || negated(0.0, false)) return "negated"
    return "OK"
}

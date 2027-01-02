class Holder<T>(val value: T)

fun compound(h: Holder<Int>): Long {
    var sum = 0L
    sum += h.value
    sum *= h.value
    return sum
}
fun mixed(h: Holder<Int>): Long = h.value + 1L
fun toDouble(h: Holder<Int>, start: Double): Double = start - h.value
fun narrowOperand(h: Holder<Byte>, start: Int): Int = start - h.value
fun declared(xs: List<Int?>): Long = xs[0]!! + 1L
fun compared(h: Holder<Int>): Boolean = 1L < h.value
fun cast(x: Any): Long = (x as Int) + 1L
fun elvis(h: Holder<Int?>): Long = (h.value ?: 0) + 1L
fun floats(h: Holder<Float>): Double = h.value + 1.0
fun chars(h: Holder<Char>): Int = h.value.code + 1

fun plusTimes(h: Holder<Int>): Float = (+h.value) * 2f
fun timesPlus(h: Holder<Short>): Float = 2f + +h.value
fun calledPlus(h: Holder<Int>): Long = h.value.unaryPlus() + 1L

fun box(): String {
    if (compound(Holder(3)) != 9L) return "compound"
    if (mixed(Holder(2)) != 3L) return "mixed"
    if (toDouble(Holder(1), 3.0) != 2.0) return "double"
    if (narrowOperand(Holder(1.toByte()), 3) != 2) return "byte"
    if (declared(listOf(4)) != 5L) return "declared"
    if (!compared(Holder(2))) return "compared"
    if (cast(5) != 6L) return "cast"
    if (elvis(Holder(null)) != 1L) return "elvis"
    if (floats(Holder(1.5f)) != 2.5) return "floats"
    if (chars(Holder('a')) != 98) return "chars"
    if (plusTimes(Holder(3)) != 6f) return "plusTimes"
    if (timesPlus(Holder(1.toShort())) != 3f) return "timesPlus"
    if (calledPlus(Holder(2)) != 3L) return "calledPlus"
    return "OK"
}

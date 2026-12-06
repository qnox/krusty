class Odd(override val start: Int, override val endInclusive: Int) : ClosedRange<Int> {
    override fun contains(value: Int): Boolean = value % 2 == 1
}
class Wide(override val start: Double, override val endInclusive: Double) : ClosedRange<Double> {
    override fun contains(value: Double): Boolean = value > 100.0
}
fun has(r: ClosedRange<Int>, v: Int): Boolean = v in r
fun hasD(r: ClosedRange<Double>, v: Double): Boolean = v in r
fun hasText(r: ClosedRange<String>, v: String): Boolean = v in r
fun <T : Comparable<T>> hasGeneric(r: ClosedRange<T>, v: T): Boolean = v in r
fun <T : Comparable<T>> lowGeneric(r: ClosedRange<T>): T = r.start
fun <T : Comparable<T>> highGeneric(r: ClosedRange<T>): T = r.endInclusive
fun low(r: ClosedRange<Int>): Int = r.start
fun high(r: ClosedRange<Int>): Int = r.endInclusive
fun empty(r: ClosedRange<Int>): Boolean = r.isEmpty()
fun box(): String {
    if (!has(1..10, 4)) return "int range"
    if (has(1..10, 11)) return "int range out"
    if (!has(Odd(1, 9), 3)) return "odd in"
    if (has(Odd(1, 9), 4)) return "odd out"
    if (!hasD(1.0..2.0, 1.5)) return "double range"
    if (hasD(1.0..2.0, 3.0)) return "double range out"
    if (!hasD(Wide(0.0, 1.0), 101.0)) return "wide in"
    if (low(3..8) != 3 || high(3..8) != 8) return "int bounds"
    if (low(Odd(5, 6)) != 5 || high(Odd(5, 6)) != 6) return "odd bounds"
    if (empty(1..2) || !empty(2..1)) return "int empty"
    if (empty(Odd(1, 2))) return "odd empty"
    val integers = 1..10
    val floats = 1.0f..2.0f
    val text = "a".."c"
    val odd = Odd(1, 9)
    if (!hasText(text, "b") || hasText(text, "d")) return "text range"
    if (!hasGeneric(integers, 4) || hasGeneric(integers, 11)) return "generic int range"
    if (!hasGeneric(floats, 1.5f) || hasGeneric(floats, 3.0f)) return "generic float range"
    if (!hasGeneric(text, "b") || hasGeneric(text, "d")) return "generic text range"
    if (!hasGeneric(odd, 3) || hasGeneric(odd, 4)) return "generic source range"
    if (lowGeneric(integers) != 1 || highGeneric(integers) != 10) return "generic int bounds"
    if (lowGeneric(floats) != 1.0f || highGeneric(floats) != 2.0f) return "generic float bounds"
    if (lowGeneric(text) != "a" || highGeneric(text) != "c") return "generic text bounds"
    if (lowGeneric(odd) != 1 || highGeneric(odd) != 9) return "generic source bounds"
    return "OK"
}

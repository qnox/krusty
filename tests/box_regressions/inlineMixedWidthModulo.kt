// The stdlib's inline mixed-width mod calls a primitive shift inside its prepared body.
fun residue(value: Long, divisor: Int): Int = value.mod(divisor)

fun box(): String {
    if (residue(-7L, 3) != 2) return "negative dividend"
    if (residue(7L, -3) != -2) return "negative divisor"
    if (residue(Long.MIN_VALUE, -1) != 0) return "minimum dividend"
    return "OK"
}

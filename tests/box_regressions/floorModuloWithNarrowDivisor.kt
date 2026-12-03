fun remainder(value: Long, divisor: Int): Int = value.mod(divisor)

fun box(): String {
    val wide = 1L shl 33
    if (remainder(wide, 3) != 2) return "wide positive operand"
    if (remainder(-wide, 3) != 1) return "negative operand"
    if (remainder(wide, -3) != -1) return "negative divisor"
    if (remainder(Long.MIN_VALUE, -1) != 0) return "minimum operand"
    return "OK"
}

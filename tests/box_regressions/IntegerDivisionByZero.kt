fun zeroInt() = 0
fun zeroLong() = 0L

var evaluation = 0
fun dividend(): Int {
    evaluation = evaluation * 10 + 1
    return 5
}
fun divisor(): Int {
    evaluation = evaluation * 10 + 2
    return 0
}

inline fun throwsArithmetic(block: () -> Any): Boolean =
    try {
        block()
        false
    } catch (e: ArithmeticException) {
        true
    }

fun divideInt(a: Int, b: Int) = a / b
fun remainderLong(a: Long, b: Long) = a % b

fun box(): String {
    if (!throwsArithmetic { 5 / zeroInt() }) return "Int div"
    if (!throwsArithmetic { 5 % zeroInt() }) return "Int rem"
    if (!throwsArithmetic { 5L / zeroLong() }) return "Long div"
    if (!throwsArithmetic { 5L % zeroLong() }) return "Long rem"
    if (!throwsArithmetic { 5.toByte() / zeroInt().toByte() }) return "Byte div"
    if (!throwsArithmetic { 5.toShort() % zeroInt().toShort() }) return "Short rem"
    if (!throwsArithmetic { dividend().div(divisor()) }) return "member div"
    if (evaluation != 12) return "operand evaluation: $evaluation"
    if (7 / 3 != 2 || 7 % 3 != 1) return "nonzero divisor"
    if (divideInt(Int.MIN_VALUE, -1) != Int.MIN_VALUE) return "MIN_VALUE / -1"
    if (remainderLong(Long.MIN_VALUE, -1L) != 0L) return "MIN_VALUE % -1"
    if ((0.0 / 0.0).isNaN().not()) return "floating zero divisor"
    return "OK"
}

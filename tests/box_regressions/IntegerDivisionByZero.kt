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

inline fun throwsArithmetic(block: () -> Any): String? =
    try {
        block()
        null
    } catch (e: ArithmeticException) {
        e.message
    }

fun box(): String {
    if (throwsArithmetic { 5 / zeroInt() } != "/ by zero") return "Int div"
    if (throwsArithmetic { 5 % zeroInt() } != "/ by zero") return "Int rem"
    if (throwsArithmetic { 5L / zeroLong() } != "/ by zero") return "Long div"
    if (throwsArithmetic { 5L % zeroLong() } != "/ by zero") return "Long rem"
    if (throwsArithmetic { 5.toByte() / zeroInt().toByte() } != "/ by zero") return "Byte div"
    if (throwsArithmetic { 5.toShort() % zeroInt().toShort() } != "/ by zero") return "Short rem"
    if (throwsArithmetic { dividend().div(divisor()) } != "/ by zero") return "member div"
    if (evaluation != 12) return "operand evaluation: $evaluation"
    if (7 / 3 != 2 || 7 % 3 != 1) return "nonzero divisor"
    if (Int.MIN_VALUE / -1 != Int.MIN_VALUE) return "MIN_VALUE / -1"
    if (Long.MIN_VALUE % -1L != 0L) return "MIN_VALUE % -1"
    if ((0.0 / 0.0).isNaN().not()) return "floating zero divisor"
    return "OK"
}

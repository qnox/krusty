fun remainderByDivisor(divisor: Long): Long = Long.MIN_VALUE % divisor

fun box(): String = try {
    "did not throw: " + remainderByDivisor(0L)
} catch (exception: ArithmeticException) {
    exception.message ?: "<null>"
}

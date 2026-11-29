fun divideByDivisor(divisor: Int): Int = 7 / divisor

fun box(): String = try {
    "did not throw: " + divideByDivisor(0)
} catch (exception: ArithmeticException) {
    exception.message ?: "<null>"
}

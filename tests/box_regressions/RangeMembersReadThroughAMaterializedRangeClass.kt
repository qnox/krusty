fun clamped(value: Double, range: ClosedFloatingPointRange<Double>): Double = value.coerceIn(range)

fun clampedInt(value: Int, range: ClosedRange<Int>): Int = value.coerceIn(range)

fun lower(range: ClosedRange<Int>): Int = range.start

fun upper(range: ClosedRange<Int>): Int = range.endInclusive

fun box(): String {
    if (clamped(5.0, 1.0..2.0) != 2.0) return "Fail double above ${clamped(5.0, 1.0..2.0)}"
    if (clamped(-5.0, 1.0..2.0) != 1.0) return "Fail double below ${clamped(-5.0, 1.0..2.0)}"
    if (clampedInt(5, 1..3) != 3) return "Fail int above ${clampedInt(5, 1..3)}"
    if (7.coerceIn(1..3) != 3) return "Fail inline int ${7.coerceIn(1..3)}"
    if (lower(4..9) != 4) return "Fail start ${lower(4..9)}"
    if (upper(4..9) != 9) return "Fail end ${upper(4..9)}"
    return "OK"
}

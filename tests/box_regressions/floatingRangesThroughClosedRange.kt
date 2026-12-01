// A floating-point range is the stdlib's own class, seen through `ClosedRange<T>` or
// `ClosedFloatingPointRange<T>`, and a program may put its own class behind either interface.
// Every bound read through the interface is the erased accessor cast back to the element type.

class Interval(override val start: Double, override val endInclusive: Double) : ClosedRange<Double>

class Percent(override val start: Float, override val endInclusive: Float) :
    ClosedFloatingPointRange<Float> {
    override fun lessThanOrEquals(a: Float, b: Float): Boolean = a <= b
}

fun width(range: ClosedRange<Double>): Double = range.endInclusive - range.start

fun <T : Comparable<T>> bounds(range: ClosedRange<T>): String = "${range.start}|${range.endInclusive}"

fun box(): String {
    val doubles: ClosedRange<Double> = 1.5..4.0
    if (width(doubles) != 2.5) return "stdlib double width ${width(doubles)}"
    if (width(Interval(-1.0, 1.0)) != 2.0) return "program double width"
    if (2.0 !in doubles || 5.0 in doubles) return "stdlib double contains"
    if (0.0 !in Interval(-1.0, 1.0) || 2.0 in Interval(-1.0, 1.0)) return "program double contains"
    if (Interval(1.0, -1.0).isEmpty() != true) return "program double isEmpty"

    val floats: ClosedFloatingPointRange<Float> = 0.25f..0.75f
    if (floats.start != 0.25f || floats.endInclusive != 0.75f) return "stdlib float bounds"
    val percent: ClosedFloatingPointRange<Float> = Percent(0f, 100f)
    if (percent.start != 0f || percent.endInclusive != 100f) return "program float bounds"
    if (50f !in percent || 101f in percent) return "program float contains"
    if (!Percent(1f, Float.NaN).isEmpty()) return "program float NaN isEmpty"

    if (bounds(doubles) != "1.5|4.0") return "generic double ${bounds(doubles)}"
    if (bounds(floats) != "0.25|0.75") return "generic float ${bounds(floats)}"
    if (bounds(Interval(2.0, 3.0)) != "2.0|3.0") return "generic program"

    if (doubles.toString() != "1.5..4.0") return "toString $doubles"
    if (doubles != 1.5..4.0 || doubles.hashCode() != (1.5..4.0).hashCode()) return "equality"
    if ((2.0..1.0) != (3.0..0.0)) return "empty ranges are equal"
    if ((0.0..Double.NaN).contains(0.0)) return "NaN bound"
    return "OK"
}

// A class implementing `ClosedFloatingPointRange` with an applied primitive type: its `start` and
// `endInclusive` read through the interface's generic declaration, and `lessThanOrEquals` and the
// interface's default members reach the implementation.
class Inverted(private val low: Float, private val high: Float) : ClosedFloatingPointRange<Float> {
    override val endInclusive: Float = low
    override val start: Float = high
    override fun lessThanOrEquals(a: Float, b: Float) = a >= b
}

fun box(): String {
    val range: ClosedFloatingPointRange<Float> = Inverted(1.0f, 2.0f)
    if (range.start != 2.0f) return "start: " + range.start
    if (range.endInclusive != 1.0f) return "endInclusive: " + range.endInclusive
    if (!range.lessThanOrEquals(1.0f, 0.5f)) return "lessThanOrEquals"
    if (1.5f !in range) return "contains"
    if (range.isEmpty()) return "isEmpty"
    return "OK"
}

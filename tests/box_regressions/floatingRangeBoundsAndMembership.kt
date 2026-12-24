// The bounds, membership and emptiness, at both widths.
fun box(): String {
    val range = 0.0..2.0
    if (1.0 !in range) return "fail in"
    if (3.0 in range) return "fail out"
    if (0.0 !in range || 2.0 !in range) return "fail ends"
    if (range.start != 0.0) return "fail start"
    if (range.endInclusive != 2.0) return "fail endInclusive"
    if (range.isEmpty()) return "fail isEmpty"
    if (!(2.0..0.0).isEmpty()) return "fail reversed"
    val floats = 0.0f..2.0f
    if (1.0f !in floats) return "fail float in"
    if (floats.start != 0.0f) return "fail float start"
    if (floats.endInclusive != 2.0f) return "fail float end"
    return "OK"
}

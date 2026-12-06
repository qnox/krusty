// A range held under the plainer `ClosedRange<Double>` is the same object and answers the same.
fun box(): String {
    val range: ClosedRange<Double> = 0.0..2.0
    if (1.0 !in range) return "fail in"
    if (range.start != 0.0) return "fail start"
    if (range.endInclusive != 2.0) return "fail endInclusive"
    if (range.isEmpty()) return "fail isEmpty"
    return "OK"
}

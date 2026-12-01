// A NaN bound makes the range empty, and a NaN value belongs to nothing.
fun box(): String {
    val nan = Double.NaN
    val range = 0.0..nan
    if (1.0 in range) return "fail in"
    if (0.0 in range) return "fail start in"
    if (nan in range) return "fail nan in"
    if (!range.isEmpty()) return "fail isEmpty"
    if (nan in 0.0..2.0) return "fail nan in an ordinary range"
    if (!(nan..nan).isEmpty()) return "fail both bounds"
    // A range written in place answers the same way one held in a variable does.
    if ((1.0 in range) != (1.0 in 0.0..nan)) return "fail agreement"
    return "OK"
}

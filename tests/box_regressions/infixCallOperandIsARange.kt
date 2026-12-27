// The operand of an infix call is a range expression: the range operator binds tighter than an
// infix call, so `a to b..c` pairs `a` with the range `b..c`.
fun box(): String {
    val pair = 1 to 2L..5L
    if (pair.first != 1 || pair.second.first != 2L || pair.second.last != 5L) return "pair: $pair"
    val bounds = Int::class to Int.MIN_VALUE.toLong()..Int.MAX_VALUE.toLong()
    if (bounds.second.first != Int.MIN_VALUE.toLong()) return "bounds: ${bounds.second}"
    val open = "k" to 0..<3
    if (open.second.last != 2) return "open: ${open.second}"
    val stepped = 1..6 step 2
    if (stepped.toList() != listOf(1, 3, 5)) return "stepped: ${stepped.toList()}"
    return "OK"
}

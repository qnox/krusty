// WITH_STDLIB
// Only the `contains` call an `in` or `!in` wrote compares the value with a range literal's bounds,
// whatever the range is written as: in parentheses, as an explicit `rangeTo` call, or as a `when`
// branch. An explicit `(a..b).contains(x)` call builds the range and calls it. An `Int` literal
// tested against a `Long` range is the `Long` constant the selected `contains` receives.
fun explicitCall(value: Int): Boolean = (1..3).contains(value)

fun explicitCharCall(value: Char): Boolean = ('a'..'c').contains(value)

fun parenthesized(value: Int): Boolean = value in (1..3)

fun explicitRangeTo(value: Int): Boolean = value in 1.rangeTo(3)

fun notInRangeTo(value: Char): Boolean = value !in 'A'.rangeTo('Z')

fun whenBranch(value: Int): String =
    when (value) {
        in (1..3) -> "low"
        !in (1..9) -> "out"
        else -> "high"
    }

fun intLiteralInLongRange(): Boolean = 0 in 1L until 3L

fun intLiteralNotInLongRange(): Boolean = 2 !in 1L..3L

fun box(): String {
    if (!explicitCall(2) || explicitCall(4)) return "explicit call"
    if (!explicitCharCall('b') || explicitCharCall('d')) return "explicit char call"
    if (!parenthesized(1) || parenthesized(0)) return "parenthesized"
    if (!explicitRangeTo(3) || explicitRangeTo(4)) return "rangeTo"
    if (!notInRangeTo('a') || notInRangeTo('Q')) return "not in rangeTo"
    if (whenBranch(2) != "low" || whenBranch(12) != "out" || whenBranch(5) != "high") return "when"
    if (intLiteralInLongRange()) return "int literal in long range"
    if (intLiteralNotInLongRange()) return "int literal not in long range"
    return "OK"
}

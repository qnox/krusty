// The stdlib `listOf(element)` is chosen over `listOf(vararg elements)` for an integer literal
// element under a `List<Long>` expectation, as it is for an `Int` element, and the literal then
// widens to `Long`, whether it is written `1` or `-1`.
fun pick(xs: List<Long>): String = "longs"
fun pick(xs: Any): String = "any"

fun first(xs: List<Long>): Long = xs[0]

fun box(): String {
    val plain = pick(listOf(1))
    val negative = pick(listOf(-1))
    val single = first(listOf(-2))
    return if (plain == "longs" && negative == "longs" && single == -2L) "OK"
    else "FAIL: $plain $negative $single"
}

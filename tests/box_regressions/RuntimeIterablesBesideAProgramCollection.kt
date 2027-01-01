// A range is still walked when the program also uses an unsigned array, which is a collection too.
// OPT_IN: kotlin.ExperimentalUnsignedTypes

fun box(): String {
    val unsigned = uintArrayOf(1u, 2u)
    var seen = ""
    for (element in unsigned) seen += element
    var at = 0
    val wide = ulongArrayOf(3uL)
    while (at < wide.size) seen += wide[at++]
    if (seen != "123") return "walked $seen"
    val stepped = (1..6 step 2).toList()
    if (stepped != listOf(1, 3, 5)) return "toList $stepped"
    val set = (1..unsigned.size).toSet()
    if (set != setOf(1, 2)) return "toSet $set"
    val widened: Iterable<UInt> = unsigned
    val copied = widened.toList()
    return if (copied == listOf(1u, 2u)) "OK" else "copied $copied"
}

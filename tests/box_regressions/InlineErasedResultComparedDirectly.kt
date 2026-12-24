// An inlined library function's result, held in the erased local of its type parameter, is read
// as the call's checked type wherever the call is used: stored, widened, or compared directly.
fun box(): String {
    var r = ""
    val v = listOf(2, 3, 4).first { it > 1 }
    if (v != 2) r += "V$v;"
    val w = listOf(2, 3, 4).first { it > 2 }
    if (w != 3) r += "W$w;"
    if (listOf(2, 3, 4).first { it > 2 } != 3) r += "X;"
    val any: Any = listOf(2, 3, 4).first { it > 2 }
    if (any != 3) r += "Y$any;"
    if (listOf(2, 3, 4).firstOrNull { it > 2 } != 3) r += "Z;"
    return if (r == "") "OK" else r
}

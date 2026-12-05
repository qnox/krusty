// Kotlin's answers for `range_progression_members.c`, including both receiver directions and
// the hash of each integral range and progression.
fun box(): String = buildString {
    appendLine("${1..10} | ${1..10 step 2} | ${10 downTo 1} | ${1..3 step 1} | " +
        "${(1..9 step 3).reversed()} | ${5L downTo 1L step 2} | ${'a'..'e' step 2} | " +
        "${'e' downTo 'a'}")
    appendLine("${(10 downTo 1) == (10..1)} ${(10..1) == (10 downTo 1)} " +
        "${(1..9 step 2) == (1..9 step 4)} ${(1..10 step 2) == (1..9 step 2)}")
    appendLine("${(1..3 step 1) == (1..3)} ${(1..3) == (1..3 step 1)} " +
        "${(1 downTo 10) == (5..1)} ${(5..1) == (1 downTo 10)} ${(1..3) == (1..3)}")
    appendLine("${(1..10).hashCode()} ${(1..10 step 2).hashCode()} " +
        "${(10 downTo 1).hashCode()} ${(5L downTo 1L step 2).hashCode()} " +
        "${('a'..'e' step 2).hashCode()} ${(1 downTo 10).hashCode()}")
    fun pair(range: Any, one: Any, two: Any, emptyRange: Any, emptyProgression: Any) {
        appendLine("${range == one} ${one == range} ${range == two} " +
            "${emptyRange == emptyProgression} ${emptyProgression == emptyRange} " +
            "${range.hashCode()} ${one.hashCode()} ${emptyRange.hashCode()} ${emptyProgression.hashCode()}")
    }
    pair(1..5, 1..5 step 1, 1..5 step 2, 5..1, 1 downTo 5)
    val longs = 4294967300L..4294967304L
    pair(longs, longs step 1L, longs step 2L, 5L..1L, 1L downTo 5L)
    val chars = 'a'..'e'
    pair(chars, chars step 1, chars step 2, 'e'..'a', 'a' downTo 'e')
    val uints = 4000000000u..4000000004u
    pair(uints, uints step 1, uints step 2, 5u..1u, 1u downTo 5u)
    val ulongs = 9223372036854775808uL..9223372036854775812uL
    pair(ulongs, ulongs step 1L, ulongs step 2L, 5uL..1uL, 1uL downTo 5uL)
}

val whole: IntRange = 1..3

class Ranges(val longs: LongRange, val ulongs: ULongRange, val uints: UIntRange) {
    fun long(x: Long) = x in longs
    fun ulong(x: ULong) = x in ulongs
    fun byteOfUInt(x: UByte) = x in uints
    fun notUInt(x: UInt) = x !in ulongs
    fun ulongOfUInt(x: ULong) = x in uints
    fun byteOfLong(x: Byte) = x in longs
    fun smartNullable(chars: CharRange?) = chars != null && 'b' in chars
}

var made = 0

fun make(): IntRange {
    made++
    return 1..3
}

fun parameter(x: Int, r: IntRange) = x in r
fun character(x: Char, r: CharRange) = x in r
fun outside(x: Int, r: IntRange) = x !in r
fun explicit(x: Int, r: IntRange) = r.contains(x)
fun progression(x: Int, r: IntProgression) = x in r
fun closed(x: Int, r: ClosedRange<Int>) = x in r
fun computed(x: Int) = x in make()
fun operandsOnce() = make().first in make()
fun wider(x: Long, r: IntRange) = x in r
fun narrower(x: Int, r: LongRange) = x in r
fun nullable(x: Int?, r: IntRange) = x in r
fun property(x: Int) = x in whole
fun branch(x: Int, r: IntRange) = when (x) {
    in r -> 1
    !in whole -> 2
    else -> 3
}
fun smart(x: Int, r: Any) = r is IntRange && x in r
fun smartValue(x: Any, r: IntRange) = x is Int && x in r

fun literalOfUInt(x: ULong, a: UInt, b: UInt) = x in a..b

fun box(): String {
    val r = 2..4
    val ranges = Ranges(1L..5L, 2uL..6uL, 1u..3u)
    val results = listOf(
        parameter(2, r), parameter(5, r), character('b', 'a'..'c'), outside(1, r),
        explicit(3, r), progression(3, 1..5 step 2), closed(4, r), computed(2),
        operandsOnce(), wider(3L, r), narrower(5, 1L..4L), nullable(null, r), nullable(4, r),
        property(1), ranges.long(5L), ranges.ulong(7uL), ranges.byteOfUInt(2u.toUByte()),
        ranges.notUInt(7u), ranges.byteOfLong(3), ranges.smartNullable('a'..'c'),
        ranges.smartNullable(null), smart(3, r), smart(3, "r"), smartValue(3, r),
        ranges.ulongOfUInt(2uL), ranges.ulongOfUInt(4294967298uL), literalOfUInt(4294967298uL, 1u, 3u),
    ).joinToString("") { if (it) "1" else "0" }
    val branches = "${branch(3, r)}${branch(7, r)}${branch(1, r)}"
    if (made != 3) return "made $made"
    return if (results == "101111111100111011110101100" && branches == "123") "OK"
    else "fail: $results $branches"
}

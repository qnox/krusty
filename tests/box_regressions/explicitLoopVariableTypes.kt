fun sumNullableInt(acc: Int, value: Int?): Int = acc + value!!

fun sumNullableUInt(acc: UInt, value: UInt?): UInt = acc + value!!

fun takeNullableInt(value: Int?) {}

fun takeAny(value: Any) {}

fun takeNumber(value: Number) {}

fun digitsUpto(start: Int, end: Int): Int {
    var sum = 0
    for (i: Int? in start..end) {
        takeNullableInt(i)
        sum = sum * 10 + i!!
    }
    return sum
}

fun box(): String {
    var intLit = 0
    for (i: Int? in 1..3) {
        intLit = sumNullableInt(intLit, i)
    }
    if (intLit != 6) return "fail intLit: $intLit"

    val intRange = 1..3
    var intRangeSum = 0
    for (i: Int? in intRange) {
        intRangeSum = sumNullableInt(intRangeSum, i)
    }
    if (intRangeSum != 6) return "fail intRange: $intRangeSum"

    val intProg: IntProgression = 1..3
    var intProgSum = 0
    for (i: Int? in intProg) {
        intProgSum = sumNullableInt(intProgSum, i)
    }
    if (intProgSum != 6) return "fail intProg: $intProgSum"

    var downSum = 0
    for (i: Int? in 4 downTo 1) {
        downSum = downSum * 10 + (i ?: 0)
    }
    if (downSum != 4321) return "fail downTo: $downSum"

    var arrIdxSum = 0
    for (i: Int? in arrayOf("a", "b", "c", "d").indices) {
        takeNullableInt(i)
        arrIdxSum += i ?: 0
    }
    if (arrIdxSum != 6) return "fail arrIdx: $arrIdxSum"

    var listIdxSum = 0
    for (i: Int? in listOf("a", "b", "c", "d").indices) {
        takeNullableInt(i)
        listIdxSum += i ?: 0
    }
    if (listIdxSum != 6) return "fail listIdx: $listIdxSum"

    val digits = digitsUpto(1, 4)
    if (digits != 1234) return "fail digits: $digits"

    var uintLit = 0u
    for (i: UInt? in 1u..3u) {
        uintLit = sumNullableUInt(uintLit, i)
    }
    if (uintLit != 6u) return "fail uintLit: $uintLit"

    val uIntRange = 1u..3u
    var uintRangeSum = 0u
    for (i: UInt? in uIntRange) {
        uintRangeSum = sumNullableUInt(uintRangeSum, i)
    }
    if (uintRangeSum != 6u) return "fail uintRange: $uintRangeSum"

    for (i: Any in intRange) {
        takeAny(i)
    }
    for (i: Number in intRange) {
        takeNumber(i)
    }
    for (i: Any in uIntRange) {
        takeAny(i)
    }

    var chars = ""
    for (c: Char? in "abcd") {
        chars = "$chars$c"
    }
    if (chars != "abcd") return "fail chars: $chars"

    var floatSum = 0.0f
    for (x: Any in floatArrayOf(1.5f, 2.5f)) {
        takeAny(x)
        floatSum += x as Float
    }
    if (floatSum != 4.0f) return "fail floatSum: $floatSum"

    var doubleSum = 0.0
    for (x: Comparable<*> in doubleArrayOf(1.5, 2.5)) {
        takeAny(x)
        doubleSum += x as Double
    }
    if (doubleSum != 4.0) return "fail doubleSum: $doubleSum"

    var intArrSum = 0
    for (x: Any in intArrayOf(1, 2, 3)) {
        takeAny(x)
        intArrSum += x as Int
    }
    if (intArrSum != 6) return "fail intArrSum: $intArrSum"

    return "OK"
}

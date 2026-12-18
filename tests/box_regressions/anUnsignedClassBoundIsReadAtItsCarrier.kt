fun <T : X, X : Comparable<UInt>> testContains(arg: T): Boolean where X : UInt = arg in 1U..10U

class Carrier {
    fun <T : X, X : Comparable<UInt>> member(arg: T): Boolean where X : UInt = arg in 1U..10U
}

fun <T : X, X : Comparable<UInt>> named(before: Int, arg: T): Boolean where X : UInt =
    before == 1 && arg in 1U..10U

fun <T : X, X : Comparable<UInt>> omittedBefore(skip: Int = 7, arg: T): Int where X : UInt =
    skip + arg.toInt()

fun <T : X, X : Comparable<UInt>> omittedAfter(arg: T, skip: Int = 7): Int where X : UInt =
    skip + arg.toInt()

fun box(): String {
    if (!testContains(3U)) return "FAIL contains"
    if (testContains(0U)) return "FAIL contains zero"
    if (!Carrier().member<UInt, UInt>(3U)) return "FAIL member"
    if (!named(arg = 4U, before = 1)) return "FAIL named"
    if (named(arg = 0U, before = 1)) return "FAIL named zero"
    if (omittedBefore(arg = 3U) != 10) return "FAIL default before"
    if (omittedAfter(3U) != 10) return "FAIL default after"
    return "OK"
}

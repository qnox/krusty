// WITH_STDLIB
var evaluated = 0

fun next(): Char {
    evaluated++
    return 'x'
}

var rendered = 0

class Recorded {
    override fun toString(): String {
        rendered++
        return "r"
    }
}

fun box(): String {
    val sb = StringBuilder("ace")
    sb.insert(1, 'b').insert(3, "d")
    if (sb.toString() != "abcde") return "fail middle: $sb"
    sb.insert(0, 12).insert(sb.length, '!')
    if (sb.toString() != "12abcde!") return "fail ends: $sb"
    try {
        sb.insert(99, next())
        return "fail range"
    } catch (e: IndexOutOfBoundsException) {
    }
    val pair = StringBuilder("\uD83D\uDE00")
    pair.insert(1, 'X')
    if (pair.length != 3 || pair[0].code != 0xD83D || pair[1] != 'X' || pair[2].code != 0xDE00) {
        return "fail between surrogate halves"
    }
    val chars = StringBuilder("ad")
    chars.insert(1, charArrayOf('b', 'c'))
    if (chars.toString() != "abcd") return "fail char array: $chars"
    try {
        sb.insert(99, Recorded())
        return "fail recorded range"
    } catch (e: IndexOutOfBoundsException) {
    }
    if (rendered != 1) return "fail value not rendered before the index check"
    if (evaluated != 1) return "fail value not evaluated before the index check"
    return "OK"
}

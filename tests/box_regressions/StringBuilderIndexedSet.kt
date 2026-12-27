// WITH_STDLIB

fun bump(s: StringBuilder) {
    s[0]++
}

fun box(): String {
    val sb = StringBuilder("ab")
    sb[1] = 'z'
    bump(sb)
    if (sb.toString() != "bz") return sb.toString()
    // A unit whose encoding is wider than the one it replaces.
    sb[0] = '\u00e9'
    sb[1] = '\u20ac'
    if (sb.length != 2 || sb[0] != '\u00e9' || sb[1] != '\u20ac') return "wide: $sb"
    sb[0] = 'a'
    if (sb.toString() != "a\u20ac") return "narrowed: $sb"
    try {
        sb[2] = 'x'
        return "no exception past the end"
    } catch (e: IndexOutOfBoundsException) {
    }
    try {
        sb[-1] = 'x'
        return "no exception below zero"
    } catch (e: IndexOutOfBoundsException) {
    }
    var calls = 0
    fun next(): Char {
        calls++
        return 'q'
    }
    try {
        sb[5] = next()
        return "no exception for side-effect value"
    } catch (e: IndexOutOfBoundsException) {
    }
    if (calls != 1) return "value not evaluated before bounds check: $calls"
    return if (sb.toString() == "a\u20ac") "OK" else "changed: $sb"
}

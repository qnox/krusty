// WITH_STDLIB
fun box(): String {
    val sb = StringBuilder("ace")
    sb.insert(1, 'b').insert(3, "d")
    if (sb.toString() != "abcde") return "fail middle: $sb"
    sb.insert(0, 12).insert(sb.length, '!')
    if (sb.toString() != "12abcde!") return "fail ends: $sb"
    try {
        sb.insert(99, 'x')
        return "fail range"
    } catch (e: IndexOutOfBoundsException) {
    }
    return "OK"
}

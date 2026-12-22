// `Char.toString()` and `Char + String` produce the one-unit string, including a lone surrogate.
fun box(): String {
    val c = 'x'
    if (c.toString() != "x") return "fail toString"
    if (c + "yz" != "xyz") return "fail plus"
    val pair = "😀"
    if (pair[0].toString().length != 1) return "fail high half"
    if (pair[0].toString() + pair[1] != pair) return "fail rejoined pair"
    return "OK"
}

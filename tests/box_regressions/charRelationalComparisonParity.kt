private fun localZeroCharCompare(): Boolean {
    val c1: Char = Char.MIN_VALUE
    val c2 = c1 - 1
    return c2 < c1
}

private fun bothLocalConstantChars(): Boolean {
    val a = 0xFFFF.toChar()
    val b = 0.toChar()
    return a < b
}

private fun literalZeroChar(x: Char): Boolean = x < '\u0000'

private fun charEqualityWithLocalZero(x: Char): Boolean {
    val z: Char = Char.MIN_VALUE
    return x == z
}

private fun charOrderingOps(a: Char, b: Char): Int {
    var n = 0
    if (a < b) n += 1
    if (a <= b) n += 2
    if (b > a) n += 4
    if (b >= a) n += 8
    return n
}

fun box(): String {
    if (localZeroCharCompare()) return "fail localZeroCharCompare"
    if (bothLocalConstantChars()) return "fail bothLocalConstantChars"
    if (literalZeroChar('a')) return "fail literalZeroChar"
    if (!charEqualityWithLocalZero('\u0000')) return "fail charEqualityWithLocalZero true"
    if (charEqualityWithLocalZero('a')) return "fail charEqualityWithLocalZero false"
    if (charOrderingOps('a', 'b') != 15) return "fail charOrderingOps"
    return "OK"
}

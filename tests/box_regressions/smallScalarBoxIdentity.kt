// KOTLINC_VERSION: [2.5.0,)

private fun boxedInt(value: Int): Any = value
private fun boxedByte(value: Byte): Any = value
private fun boxedShort(value: Short): Any = value
private fun boxedLong(value: Long): Any = value
private fun boxedChar(value: Char): Any = value

fun box(): String {
    val lower = -128
    val upper = 127
    val sameLower = boxedInt(lower) === boxedInt(-64 - 64)
    val sameUpper = boxedInt(upper) === boxedInt(63 + 64)
    if (!sameLower || !sameUpper) return "Int"
    if (boxedByte(lower.toByte()) !== boxedByte(-128)) return "Byte"
    if (boxedShort(upper.toShort()) !== boxedShort(127)) return "Short"
    if (boxedLong(lower.toLong()) !== boxedLong(-128L)) return "Long"
    if (boxedChar(upper.toChar()) !== boxedChar('\u007f')) return "Char"
    if (boxedByte(2) === boxedInt(2)) return "numeric type identity"
    return "OK"
}

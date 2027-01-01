// A Byte or Short read from an erased generic result and widened by an arithmetic operand is
// unboxed straight into the wider type, never narrowed first.

fun <T> listOfOne(value: T): List<T> = arrayListOf(value)

fun box(): String {
    val bytes = listOfOne<Byte>(3)
    val shorts = listOfOne<Short>(4)
    if (bytes[0] + 1 != 4) return "Byte plus Int"
    if (bytes[0] + 1L != 4L) return "Byte plus Long"
    if (shorts[0] + 1 != 5) return "Short plus Int"
    if (shorts[0] + 1L != 5L) return "Short plus Long"
    if (shorts[0] + 0.5 != 4.5) return "Short plus Double"
    if (bytes[0] + 0.5f != 3.5f) return "Byte plus Float"
    return "OK"
}

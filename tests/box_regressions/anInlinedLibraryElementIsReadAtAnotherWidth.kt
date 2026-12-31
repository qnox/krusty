// An inlined library body keeps its element in an erased slot. Reading that element at another
// width or sign reads the box of the element's own type.

fun box(): String {
    val first = (1u..5u).first { it == 3u }.toInt()
    if (first != 3) return "first of a range: $first"
    val listed = listOf(1u, 2u, 3u).first { it == 3u }.toInt()
    if (listed != 3) return "first of a list: $listed"
    val largest = listOf(1u, 2u).maxOf { it }.toInt()
    if (largest != 2) return "largest: $largest"
    val wide = listOf(4000000000u).first { true }.toLong()
    if (wide != 4000000000L) return "UInt as Long: $wide"
    val long = listOf(7uL).first { true }.toLong()
    if (long != 7L) return "ULong as Long: $long"
    val byte = listOf(200.toUByte()).first { true }.toInt()
    if (byte != 200) return "UByte as Int: $byte"
    val short = listOf(60000.toUShort()).first { true }.toInt()
    if (short != 60000) return "UShort as Int: $short"
    if (listOf('a').first { true }.code != 97) return "Char code"
    var sum = 0
    (1u..3u).forEach { sum += it.toInt() }
    for (element in listOf(4u)) sum += element.toInt()
    if (sum != 10) return "walked: $sum"
    return "OK"
}

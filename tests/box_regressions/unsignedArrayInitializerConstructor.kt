// The unsigned array constructors with a size and an initializer are inline stdlib functions whose
// bodies build the backing primitive array with `IntArray(size) { ... }`-style constructors.
fun box(): String {
    val ints = UIntArray(3) { it.toUInt() + 5u }
    if (ints.size != 3) return "FAIL size ${ints.size}"
    if (ints[0] != 5u || ints[1] != 6u || ints[2] != 7u) return "FAIL ints ${ints.toList()}"
    val longs = ULongArray(2) { (it + 1).toULong() * 10uL }
    if (longs[0] != 10uL || longs[1] != 20uL) return "FAIL longs ${longs.toList()}"
    val bytes = UByteArray(2) { (it + 250).toUByte() }
    if (bytes[0] != 250.toUByte() || bytes[1] != 251.toUByte()) return "FAIL bytes ${bytes.toList()}"
    val shorts = UShortArray(2) { (it + 65000).toUShort() }
    if (shorts[1] != 65001.toUShort()) return "FAIL shorts ${shorts.toList()}"
    return "OK"
}

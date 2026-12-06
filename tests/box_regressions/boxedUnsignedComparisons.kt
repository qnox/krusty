private fun <T : Comparable<T>> ordered(small: T, large: T): Boolean =
    small.compareTo(large) == -1 && large.compareTo(small) == 1 && large.compareTo(large) == 0

fun box(): String {
    if (!ordered<UByte>(127u, 255u)) return "UByte"
    if (!ordered<UShort>(32767u, 65535u)) return "UShort"
    if (!ordered<UInt>(0x7fffffffu, 0xffffffffu)) return "UInt"
    if (!ordered<ULong>(0x7fffffffffffffffuL, 0xffffffffffffffffuL)) return "ULong"
    return "OK"
}

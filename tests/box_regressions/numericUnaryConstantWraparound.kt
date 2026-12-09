fun box(): String {
    if (Byte.MAX_VALUE.inc() != Byte.MIN_VALUE) return "Byte"
    if (Int.MAX_VALUE.inc() != Int.MIN_VALUE) return "Int"
    if (Char.MAX_VALUE.inc() != Char.MIN_VALUE) return "Char"
    if (UInt.MAX_VALUE.inc() != 0u) return "UInt"
    if (ULong.MAX_VALUE.inc() != 0uL) return "ULong"
    if (0.5.inc() != 1.5) return "Double"
    if (0u.dec() != UInt.MAX_VALUE) return "dec"
    if (255u.toUByte().inc() != 0u.toUByte()) return "UByte"
    if (UInt.MAX_VALUE.toLong() != 4_294_967_295L) return "toLong"
    return "OK"
}

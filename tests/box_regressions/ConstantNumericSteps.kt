fun box(): String {
    val byteMax = Byte.MAX_VALUE.inc()
    if (byteMax != Byte.MIN_VALUE) return "Fail byte inc: $byteMax"
    val intMax = Int.MAX_VALUE.inc()
    if (intMax != Int.MIN_VALUE) return "Fail int inc: $intMax"
    val charMax = Char.MAX_VALUE.inc()
    if (charMax != Char.MIN_VALUE) return "Fail char inc: ${charMax.code}"
    val uintMax = UInt.MAX_VALUE.inc()
    if (uintMax != 0u) return "Fail uint inc: $uintMax"
    val ulongMax = ULong.MAX_VALUE.inc()
    if (ulongMax != 0uL) return "Fail ulong inc: $ulongMax"
    val half = 0.5.inc()
    if (half != 1.5) return "Fail double inc: $half"
    val zero = 0u.dec()
    if (zero != UInt.MAX_VALUE) return "Fail uint dec: $zero"
    val ubyteMax = 255u.toUByte().inc()
    if (ubyteMax != 0u.toUByte()) return "Fail ubyte inc: $ubyteMax"
    val widened = UInt.MAX_VALUE.toLong()
    if (widened != 4294967295L) return "Fail uint toLong: $widened"
    return "OK"
}

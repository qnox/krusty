// The number of zero bits below the lowest set one, at the receiver's own width.
fun box(): String {
    if (0.countTrailingZeroBits() != 32) return "Fail int zero"
    if (1.countTrailingZeroBits() != 0) return "Fail int one"
    if (8.countTrailingZeroBits() != 3) return "Fail int eight"
    if (0x00FF0000.countTrailingZeroBits() != 16) return "Fail int high byte"
    if (Int.MIN_VALUE.countTrailingZeroBits() != 31) return "Fail int min"
    if ((-1).countTrailingZeroBits() != 0) return "Fail int minus one"
    if (0L.countTrailingZeroBits() != 64) return "Fail long zero"
    if (1L.countTrailingZeroBits() != 0) return "Fail long one"
    if ((1L shl 32).countTrailingZeroBits() != 32) return "Fail long high word"
    if ((3L shl 40).countTrailingZeroBits() != 40) return "Fail long mid"
    if (Long.MIN_VALUE.countTrailingZeroBits() != 63) return "Fail long min"
    return "OK"
}

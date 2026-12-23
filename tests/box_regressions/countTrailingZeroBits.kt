fun box(): String {
    if (0.countTrailingZeroBits() != 32) return "int zero"
    if (1.countTrailingZeroBits() != 0) return "int one"
    if (8.countTrailingZeroBits() != 3) return "int eight"
    if (Int.MIN_VALUE.countTrailingZeroBits() != 31) return "int min"
    if (0xF0000.countTrailingZeroBits() != 16) return "int sixteen"
    if (0L.countTrailingZeroBits() != 64) return "long zero"
    if (1L.countTrailingZeroBits() != 0) return "long one"
    if ((1L shl 40).countTrailingZeroBits() != 40) return "long high"
    if ((3L shl 33).countTrailingZeroBits() != 33) return "long mid"
    if (Long.MIN_VALUE.countTrailingZeroBits() != 63) return "long min"
    return "OK"
}

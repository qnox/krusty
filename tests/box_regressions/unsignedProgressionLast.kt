// A progression rounds `last` down with the stdlib's file-private unsigned remainder, on 32 and
// 64 bits.
fun box(): String {
    val stepped = UIntProgression.fromClosedRange(0u, 10u, 4)
    if (stepped.first != 0u || stepped.last != 8u) return "fail stepped ${stepped.first} ${stepped.last}"
    val wideStepped = UIntProgression.fromClosedRange(0u, UInt.MAX_VALUE, 7)
    if (wideStepped.last != UInt.MAX_VALUE - 3u) return "fail wide stepped ${wideStepped.last}"
    val longStepped = ULongProgression.fromClosedRange(0uL, ULong.MAX_VALUE, 7L)
    if (longStepped.last != ULong.MAX_VALUE - 1uL) return "fail long stepped ${longStepped.last}"
    val reversed = UIntProgression.fromClosedRange(1u, 10u, 3).reversed()
    if (reversed.first != 10u || reversed.last != 1u) return "fail reversed ${reversed.first} ${reversed.last}"
    return "OK"
}

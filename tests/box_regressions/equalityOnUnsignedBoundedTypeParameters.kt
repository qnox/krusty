// WITH_STDLIB

fun <T : UInt> sameInt(x: T, y: T): Boolean = x == y

fun <T : UInt> differentInt(x: T, y: UInt): Boolean = x != y

fun <T : ULong> sameLong(x: T, y: T): Boolean = x == y

fun <T : UByte> sameByte(x: T, y: T): Boolean = x == y

fun <T : UShort> sameShort(x: T, y: T): Boolean = x == y

fun box(): String {
    val large: UInt = 4000000000u
    val small: UInt = 1u
    if (!sameInt(large, large)) return "fail 1"
    if (sameInt(large, small)) return "fail 2"
    if (!differentInt(large, small)) return "fail 3"
    if (differentInt(large, large)) return "fail 4"
    val largeLong: ULong = 18000000000000000000uL
    val smallLong: ULong = 1uL
    if (!sameLong(largeLong, largeLong)) return "fail 5"
    if (sameLong(largeLong, smallLong)) return "fail 6"
    val largeByte: UByte = 200u
    val smallByte: UByte = 1u
    if (!sameByte(largeByte, largeByte)) return "fail 7"
    if (sameByte(largeByte, smallByte)) return "fail 8"
    val largeShort: UShort = 60000u
    val smallShort: UShort = 1u
    if (!sameShort(largeShort, largeShort)) return "fail 9"
    if (sameShort(largeShort, smallShort)) return "fail 10"
    return "OK"
}

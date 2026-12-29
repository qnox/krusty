// WITH_STDLIB

fun <T : UInt> sameInt(x: T, y: T): Boolean = x == y

fun <T : UInt> differentInt(x: T, y: UInt): Boolean = x != y

fun <T : ULong> sameLong(x: T, y: T): Boolean = x == y

fun <T : UByte> sameByte(x: T, y: T): Boolean = x == y

fun <T : UShort> sameShort(x: T, y: T): Boolean = x == y

fun <T : UInt> plainLeft(x: UInt, y: T): Boolean = x == y

fun <T : ULong> plainLeftLong(x: ULong, y: T): Boolean = x != y

fun <T : UByte> plainLeftByte(x: UByte, y: T): Boolean = x == y

fun <T : UInt> anyLeft(x: Any?, y: T): Boolean = x == y

fun <T : UInt> whenConstant(x: T): Int = when (x) {
    1u -> 1
    2u, 3u -> 2
    else -> 3
}

fun <T : UInt> whenValue(x: T, y: UInt, z: T): Int = when (x) {
    y -> 1
    z -> 2
    else -> 3
}

fun <T : UInt> whenPlainSubject(x: UInt, y: T): Int = when (x) {
    y -> 1
    else -> 3
}

fun <T : UByte> whenByte(x: T): Int = when (x) {
    200u.toUByte() -> 1
    else -> 3
}

fun <T : UInt> nullableLeft(x: T?, y: T): Boolean = x == y

fun <T : UInt> nullableRight(x: T, y: T?): Boolean = x != y

fun <T : UInt> nullableBoth(x: T?, y: T?): Boolean = x == y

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
    if (!plainLeft(large, large) || plainLeft(large, small)) return "fail 11"
    if (plainLeftLong(largeLong, largeLong) || !plainLeftLong(largeLong, smallLong)) return "fail 12"
    if (!plainLeftByte(largeByte, largeByte) || plainLeftByte(largeByte, smallByte)) return "fail 13"
    if (!anyLeft(large, large) || anyLeft(1, small)) return "fail 14"
    if (whenConstant(small) != 1 || whenConstant(3u) != 2 || whenConstant(large) != 3) return "fail 15"
    if (whenValue(large, large, small) != 1 || whenValue(small, large, small) != 2) return "fail 16"
    if (whenValue(small, large, large) != 3) return "fail 17"
    if (whenPlainSubject(large, large) != 1 || whenPlainSubject(large, small) != 3) return "fail 18"
    if (whenByte(largeByte) != 1 || whenByte(smallByte) != 3) return "fail 19"
    if (!nullableLeft(large, large) || nullableLeft(null, small)) return "fail 20"
    if (nullableRight(large, large) || !nullableRight(large, null)) return "fail 21"
    if (!nullableBoth(null as UInt?, null) || nullableBoth(large, null)) return "fail 22"
    return "OK"
}

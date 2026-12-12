fun constBytes(): UInt {
    var s = 0u
    for (i in 5u.toUByte() downTo 10u.toUByte()) {
        s += i
    }
    return s
}

fun varDownBytes(a: UByte, b: UByte): UInt {
    var s = 0u
    for (i in a downTo b) {
        s += i
    }
    return s
}

fun varShorts(a: UShort, b: UShort): UInt {
    var s = 0u
    for (i in a..b) {
        s += i
    }
    return s
}

fun steppedBytes(): UInt {
    var s = 0u
    for (i in (3u.toUByte()..8u.toUByte()) step 2) {
        s += i
    }
    return s
}

fun reversedShorts(): UInt {
    var s = 0u
    for (i in (3u.toUShort()..8u.toUShort()).reversed()) {
        s += i
    }
    return s
}

fun box(): String {
    if (constBytes() != 0u) return "constBytes=${constBytes()}"
    if (varDownBytes(202u.toUByte(), 200u.toUByte()) != 603u) return "varDownBytes"
    if (varShorts(65533u.toUShort(), 65535u.toUShort()) != 196602u) return "varShorts"
    if (steppedBytes() != 15u) return "steppedBytes=${steppedBytes()}"
    if (reversedShorts() != 33u) return "reversedShorts=${reversedShorts()}"
    val byteRange = 250u.toUByte()..255u.toUByte()
    val byteUntil = 250u.toUByte()..<255u.toUByte()
    val shortRange = 65530u.toUShort()..65535u.toUShort()
    val shortUntil = 65530u.toUShort()..<65535u.toUShort()
    if (byteRange.last != 255u || byteUntil.last != 254u) return "byteRanges"
    if (shortRange.last != 65535u || shortUntil.last != 65534u) return "shortRanges"
    return "OK"
}

@file:OptIn(ExperimentalUnsignedTypes::class)

fun sumUByte(xs: UByteArray): UInt {
    var total = 0u
    for (x in xs) {
        total += x
    }
    return total
}

fun sumUShort(xs: UShortArray): UInt {
    var total = 0u
    for (x in xs) {
        total += x
    }
    return total
}

fun sumUInt(xs: UIntArray): UInt {
    var total = 0u
    for (x in xs) {
        total += x
    }
    return total
}

fun sumULong(xs: ULongArray): ULong {
    var total = 0uL
    for (x in xs) {
        total += x
    }
    return total
}

fun indexedUByte(xs: UByteArray): String {
    var s = ""
    for ((i, x) in xs.withIndex()) {
        s += "$i:$x;"
    }
    return s
}

fun indexedUShort(xs: UShortArray): String {
    var s = ""
    for ((i, x) in xs.withIndex()) {
        s += "$i:$x;"
    }
    return s
}

fun indexedUInt(xs: UIntArray): String {
    var s = ""
    for ((i, x) in xs.withIndex()) {
        s += "$i:$x;"
    }
    return s
}

fun indexedULong(xs: ULongArray): String {
    var s = ""
    for ((i, x) in xs.withIndex()) {
        s += "$i:$x;"
    }
    return s
}

fun indexedIgnoredParts(xs: UIntArray): String {
    var s = ""
    for ((i, _) in xs.withIndex()) {
        s += "$i:${xs[i]};"
    }
    for ((_, x) in xs.withIndex()) {
        s += "$x;"
    }
    return s
}

fun box(): String {
    if (sumUByte(ubyteArrayOf(1u, 2u, 255u)) != 258u) return "fail ubyte"
    if (sumUShort(ushortArrayOf(1u, 2u, 65535u)) != 65538u) return "fail ushort"
    if (sumUInt(uintArrayOf(1u, 2u, 3u)) != 6u) return "fail uint"
    if (sumULong(ulongArrayOf(1uL, 2uL, 3uL)) != 6uL) return "fail ulong"
    if (indexedUByte(ubyteArrayOf(1u, 255u)) != "0:1;1:255;") return "fail idx ubyte"
    if (indexedUShort(ushortArrayOf(1u, 65535u)) != "0:1;1:65535;") return "fail idx ushort"
    if (indexedUInt(uintArrayOf(1u, 2u, 3u)) != "0:1;1:2;2:3;") return "fail idx uint"
    if (indexedULong(ulongArrayOf(1uL, 2uL)) != "0:1;1:2;") return "fail idx ulong"
    if (indexedIgnoredParts(uintArrayOf(4u, 5u)) != "0:4;1:5;4;5;") return "fail ignored"
    return "OK"
}

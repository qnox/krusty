@file:OptIn(ExperimentalUnsignedTypes::class)

fun sumBytes(xs: UByteArray): UInt {
    var sum = 0u
    for (x in xs) {
        sum += x
    }
    return sum
}

fun sumShorts(xs: UShortArray): UInt {
    var sum = 0u
    for (x in xs) {
        sum += x
    }
    return sum
}

fun sumInts(xs: UIntArray): UInt {
    var sum = 0u
    for (x in xs) {
        sum += x
    }
    return sum
}

fun sumLongs(xs: ULongArray): ULong {
    var sum = 0uL
    for (x in xs) {
        sum += x
    }
    return sum
}

fun sumTemp(): UInt {
    var sum = 0u
    for (x in uintArrayOf(4u, 5u, 6u)) {
        sum += x
    }
    return sum
}

fun formatWithIndex(xs: UIntArray): String {
    var s = ""
    for ((i, x) in xs.withIndex()) {
        s += "$i:$x;"
    }
    for ((i, _) in xs.withIndex()) {
        s += "$i:"
    }
    for ((_, x) in xs.withIndex()) {
        s += "$x;"
    }
    for (i in xs.indices) {
        s += "$i,"
    }
    return s
}

fun formatImplicitWithIndex(xs: UIntArray): String = with(xs) {
    var s = ""
    for ((i, x) in withIndex()) {
        s += "$i:$x;"
    }
    s
}

fun UIntArray.formatExtensionWithIndex(): String {
    var s = ""
    for ((i, x) in withIndex()) {
        s += "$i=$x;"
    }
    return s
}

fun box(): String {
    if (sumBytes(ubyteArrayOf(1u, 255u)) != 256u) return "fail bytes"
    if (sumShorts(ushortArrayOf(2u, 65535u)) != 65537u) return "fail shorts"
    if (sumInts(uintArrayOf(10u, 20u)) != 30u) return "fail ints"
    if (sumLongs(ulongArrayOf(100uL, 200uL)) != 300uL) return "fail longs"
    if (sumTemp() != 15u) return "fail temp"
    val formatted = formatWithIndex(uintArrayOf(7u, 8u))
    if (formatted != "0:7;1:8;0:1:7;8;0,1,") return "fail indexed: $formatted"
    val implicit = formatImplicitWithIndex(uintArrayOf(7u, 8u))
    if (implicit != "0:7;1:8;") return "fail implicit: $implicit"
    val extension = uintArrayOf(7u, 8u).formatExtensionWithIndex()
    if (extension != "0=7;1=8;") return "fail extension: $extension"
    return "OK"
}

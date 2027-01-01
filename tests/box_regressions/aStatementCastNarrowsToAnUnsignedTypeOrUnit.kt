// A cast written as a statement proves its target for what follows, whatever kind of type the
// target is.

fun unsignedInt(value: Any): UInt {
    value as UInt
    return value
}

fun unsignedLong(value: Any): ULong {
    value as ULong
    return value
}

fun unsignedByte(value: Any): UByte {
    value as UByte
    return value
}

fun unsignedShort(value: Any): UShort {
    value as UShort
    return value
}

fun unit(value: Any): Unit {
    value as Unit
    return value
}

fun box(): String {
    unit(Unit)
    val got = "" + unsignedInt(1u) + unsignedLong(2uL) + unsignedByte(3.toUByte()) + unsignedShort(4.toUShort())
    return if (got == "1234") "OK" else got
}

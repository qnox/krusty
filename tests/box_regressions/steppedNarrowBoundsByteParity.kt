val MaxUB = UByte.MAX_VALUE
val MinUB = UByte.MIN_VALUE
val MaxUS = UShort.MAX_VALUE
val MinUS = UShort.MIN_VALUE

fun ubyteSteppedTopLevel(): UInt {
    var s = 0u
    for (i in (MaxUB - 5u).toUByte()..MaxUB step 3) s += i
    return s
}

fun ubyteSteppedDownTopLevel(): UInt {
    var s = 0u
    for (i in (MinUB + 5u).toUByte() downTo MinUB step 3) s += i
    return s
}

fun ubyteSteppedLocalVals(a: UByte, b: UByte): UInt {
    var s = 0u
    for (i in a..b step 3) s += i
    return s
}

fun ubyteSteppedLocalVars(a0: UByte, b0: UByte): UInt {
    var a = a0
    var b = b0
    var s = 0u
    for (i in a..b step 3) {
        s += i
        a = b
        b = a0
    }
    return s
}

fun ubyteReversedThenStep(): UInt {
    var s = 0u
    for (i in ((MaxUB - 5u).toUByte()..MaxUB).reversed() step 3) s += i
    return s
}

fun ubyteStepThenReversed(): UInt {
    var s = 0u
    for (i in ((MaxUB - 5u).toUByte()..MaxUB step 3).reversed()) s += i
    return s
}

fun ubyteDoubleStep(): UInt {
    var s = 0u
    for (i in ((MaxUB - 5u).toUByte()..MaxUB step 2) step 3) s += i
    return s
}

fun ubyteDynamicStep(k: Int): UInt {
    var s = 0u
    for (i in (MaxUB - 5u).toUByte()..MaxUB step k) s += i
    return s
}

fun ubyteConstFirst(): UInt {
    var s = 0u
    for (i in 1u.toUByte()..MinUB step 3) s += i
    return s
}

fun ubyteConstLast(): UInt {
    var s = 0u
    for (i in (MaxUB - 5u).toUByte()..255u.toUByte() step 3) s += i
    return s
}

fun ushortSteppedTopLevel(): UInt {
    var s = 0u
    for (i in (MaxUS - 5u).toUShort()..MaxUS step 3) s += i
    return s
}

fun ushortSteppedDownTopLevel(): UInt {
    var s = 0u
    for (i in (MinUS + 5u).toUShort() downTo MinUS step 3) s += i
    return s
}

fun signedByteSteppedVals(a: Byte, b: Byte): Int {
    var s = 0
    for (i in a..b step 3) s += i
    return s
}

fun signedByteSteppedExpr(a: Byte, b: Byte): Int {
    var s = 0
    for (i in (a + 1).toByte()..(b - 1).toByte() step 3) s += i
    return s
}

fun signedShortSteppedExpr(a: Short, b: Short): Int {
    var s = 0
    for (i in (a + 1).toShort()..(b - 1).toShort() step 3) s += i
    return s
}

fun mixedIntLongZeroStep(n: Int): Long {
    var s = 0L
    for (i in 0L..n step 3L) s += i
    return s
}

fun mixedIntLongValsStep(a: Int, b: Long): Long {
    var s = 0L
    for (i in a..b step 3L) s += i
    return s
}

fun mixedIntLongExprStep(a: Int, b: Long): Long {
    var s = 0L
    for (i in (a + 1)..b step 3L) s += i
    return s
}

fun unsteppedZeroToByte(b: Byte): Int {
    var s = 0
    for (i in 0..b) s += i
    return s
}

fun unsteppedZeroLongToInt(n: Int): Long {
    var s = 0L
    for (i in 0L..n) s += i
    return s
}

fun unsteppedUByteVals(a: UByte, b: UByte): UInt {
    var s = 0u
    for (i in a..b) s += i
    return s
}

fun box(): String {
    if (ubyteSteppedTopLevel() != 503u) return "ubyteSteppedTopLevel"
    if (ubyteSteppedDownTopLevel() != 7u) return "ubyteSteppedDownTopLevel"
    if (ubyteSteppedLocalVals(250u.toUByte(), 255u.toUByte()) != 503u) return "ubyteSteppedLocalVals"
    if (ubyteSteppedLocalVars(250u.toUByte(), 255u.toUByte()) != 503u) return "ubyteSteppedLocalVars"
    if (ubyteReversedThenStep() != 507u) return "ubyteReversedThenStep"
    if (ubyteStepThenReversed() != 503u) return "ubyteStepThenReversed"
    if (ubyteDoubleStep() != 503u) return "ubyteDoubleStep"
    if (ubyteDynamicStep(3) != 503u) return "ubyteDynamicStep"
    if (ubyteConstFirst() != 0u) return "ubyteConstFirst"
    if (ubyteConstLast() != 503u) return "ubyteConstLast"
    if (ushortSteppedTopLevel() != 131063u) return "ushortSteppedTopLevel"
    if (ushortSteppedDownTopLevel() != 7u) return "ushortSteppedDownTopLevel"
    if (signedByteSteppedVals(1.toByte(), 7.toByte()) != 12) return "signedByteSteppedVals"
    if (signedByteSteppedExpr(0.toByte(), 8.toByte()) != 12) return "signedByteSteppedExpr"
    if (signedShortSteppedExpr(0.toShort(), 8.toShort()) != 12) return "signedShortSteppedExpr"
    if (mixedIntLongZeroStep(7) != 9L) return "mixedIntLongZeroStep"
    if (mixedIntLongValsStep(1, 7L) != 12L) return "mixedIntLongValsStep"
    if (mixedIntLongExprStep(0, 7L) != 12L) return "mixedIntLongExprStep"
    if (unsteppedZeroToByte(4.toByte()) != 10) return "unsteppedZeroToByte"
    if (unsteppedZeroLongToInt(4) != 10L) return "unsteppedZeroLongToInt"
    if (unsteppedUByteVals(251u.toUByte(), 253u.toUByte()) != 756u) return "unsteppedUByteVals"
    return "OK"
}

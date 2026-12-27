// LANGUAGE: +IntrinsicConstEvaluation
// WITH_STDLIB

import kotlin.experimental.and
import kotlin.experimental.inv
import kotlin.experimental.or
import kotlin.experimental.xor

fun <T> id(value: T): T = value

const val ubyteZero = 0u.toUByte()
const val ubyteOne = 1u.toUByte()
const val ubyteTwo = 2u.toUByte()
const val ubyteMax = UByte.MAX_VALUE

const val ushortZero = 0u.toUShort()
const val ushortTwo = 2u.toUShort()

const val uintTwo = 2u
const val uintFour = 4u
const val ulongTwo = 2UL

const val unsignedCompareSame = uintTwo.compareTo(uintFour)
const val unsignedCompareMixed = ubyteTwo.compareTo(ulongTwo)
const val unsignedLtSame = uintTwo < uintFour
const val unsignedGeMixed = ulongTwo >= ubyteTwo
const val unsignedEqOp = ubyteMax == 0u.toUByte().inv()

const val ubytePlus = ubyteOne + ubyteTwo
const val ubyteFloorDiv = ubyteTwo.floorDiv(ubyteMax)
const val ubyteMod = 7u.toUShort().mod(ubyteTwo)
const val ubyteAnd = ubyteOne.and(ubyteTwo)
const val ubyteOr = ubyteOne or ubyteTwo
const val ubyteXor = ubyteMax xor ubyteOne
const val ubyteInv = ubyteZero.inv()

const val ushortAnd = 12u.toUShort() and 10u.toUShort()
const val ushortInv = 1u.toUShort().inv()

const val uintShl = uintTwo.shl(33)
const val uintShr = UInt.MAX_VALUE shr 1
const val uintInv = uintTwo.inv()
const val ulongShl = ulongTwo.shl(65)
const val ulongShr = ULong.MAX_VALUE shr 63
const val ulongInv = 1UL.inv()

const val byteExpAnd = 12.toByte() and 10.toByte()
const val byteExpOr = 1.toByte().or(2.toByte())
const val byteExpXor = (-1).toByte() xor 1.toByte()
const val byteExpInv = 0.toByte().inv()

const val shortExpAnd = 12.toShort() and 10.toShort()
const val shortExpOr = 1.toShort().or(2.toShort())
const val shortExpXor = (-1).toShort() xor 1.toShort()
const val shortExpInv = 1.toShort().inv()

const val eqIntFalse = 1.equals(2)
const val eqCrossFalse = false.equals(1)
const val eqDoubleNegZero = 0.0.equals(-0.0)
const val eqDoubleNaN = Double.NaN.equals(Double.NaN)
const val eqStringTrue = "ab".equals("ab")
const val eqUnsignedTrue = ubyteMax.equals(0u.toUByte().inv())
const val eqUnsignedDiff = ubyteOne.equals(1u)
const val eqUnsignedStr = ubyteOne.equals("x")

fun runtimeExperimentalBitwise(): String {
    val b = (12.toByte() and 10.toByte()) or 1.toByte() xor 3.toByte().inv()
    val s = (12.toShort() and 10.toShort()) or 1.toShort() xor 1.toShort().inv()
    return "$b|$s"
}

fun readConsts(): String =
    "$unsignedCompareSame|$unsignedCompareMixed|$unsignedLtSame|$unsignedGeMixed|$unsignedEqOp|" +
        "$ubytePlus|$ubyteFloorDiv|$ubyteMod|$ubyteAnd|$ubyteOr|$ubyteXor|$ubyteInv|" +
        "$ushortAnd|$ushortInv|$uintShl|$uintShr|$uintInv|$ulongShl|$ulongShr|$ulongInv|" +
        "$byteExpAnd|$byteExpOr|$byteExpXor|$byteExpInv|" +
        "$shortExpAnd|$shortExpOr|$shortExpXor|$shortExpInv|" +
        "$eqIntFalse|$eqCrossFalse|$eqDoubleNegZero|$eqDoubleNaN|$eqStringTrue|$eqUnsignedTrue|$eqUnsignedDiff|$eqUnsignedStr"

fun box(): String {
    if (id(ubyteAnd) != 0u.toUByte()) return "fail:ubyteAnd"
    if (id(ubyteInv) != 255u.toUByte()) return "fail:ubyteInv"
    if (id(ushortInv) != 65534u.toUShort()) return "fail:ushortInv"
    if (id(uintInv) != 4294967293u) return "fail:uintInv"
    if (id(ulongShr) != 1UL) return "fail:ulongShr"
    if (id(byteExpInv) != (-1).toByte()) return "fail:byteExpInv"
    if (id(shortExpInv) != (-2).toShort()) return "fail:shortExpInv"
    if (id(eqDoubleNaN) != true || id(eqDoubleNegZero) != false) return "fail:equals"

    val consts = readConsts()
    val expected =
        "-1|0|true|true|true|" +
            "3|0|1|0|3|254|255|" +
            "8|65534|4|2147483647|4294967293|4|1|18446744073709551614|" +
            "8|3|-2|-1|" +
            "8|3|-2|-2|" +
            "false|false|false|true|true|true|false|false"
    if (consts != expected) return "fail:consts=$consts"
    if (runtimeExperimentalBitwise() != "-11|-9") return "fail:runtime=${runtimeExperimentalBitwise()}"
    return "OK"
}

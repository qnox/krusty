const val HIGH_BIT: UInt = 2147483648u
const val HIGH_BIT_PLUS_ONE: UInt = 2147483649u
const val HIGH_BIT_PLUS_TWO: UInt = 2147483650u

fun denseUInt(x: UInt): String =
    when (x) {
        0u -> "zero"
        1u -> "one"
        2u -> "two"
        else -> "other"
    }

fun sparseUInt(x: UInt): String =
    when (x) {
        0u -> "zero"
        HIGH_BIT -> "high"
        4294967295u -> "max"
        else -> "other"
    }

fun highDenseUInt(x: UInt): String =
    when (x) {
        HIGH_BIT -> "h0"
        HIGH_BIT_PLUS_ONE -> "h1"
        HIGH_BIT_PLUS_TWO -> "h2"
        else -> "other"
    }

fun multiKeyUInt(x: UInt): String =
    when (x) {
        0u, 1u -> "small"
        2u, HIGH_BIT -> "edge"
        else -> "other"
    }

fun nextUInt(): UInt = 1u

fun callSubjectUInt(): String =
    when (nextUInt()) {
        0u -> "zero"
        1u -> "one"
        2u -> "two"
        else -> "other"
    }

fun nonSwitchUnsignedAndNullable(b: UByte, s: UShort, l: ULong, n: UInt?): String {
    val rb =
        when (b) {
            0u.toUByte() -> "b0"
            1u.toUByte() -> "b1"
            200u.toUByte() -> "b200"
            else -> "bx"
        }
    val rs =
        when (s) {
            0u.toUShort() -> "s0"
            1u.toUShort() -> "s1"
            40000u.toUShort() -> "s40k"
            else -> "sx"
        }
    val rl =
        when (l) {
            0UL -> "l0"
            1UL -> "l1"
            9223372036854775808UL -> "lhigh"
            else -> "lx"
        }
    val rn =
        when (n) {
            0u -> "n0"
            1u -> "n1"
            null -> "nnull"
            else -> "nx"
        }
    return "$rb:$rs:$rl:$rn"
}

fun box(): String {
    if (denseUInt(0u) != "zero" || denseUInt(1u) != "one" || denseUInt(2u) != "two" || denseUInt(9u) != "other") {
        return "fail-dense"
    }
    if (sparseUInt(0u) != "zero" || sparseUInt(HIGH_BIT) != "high" || sparseUInt(4294967295u) != "max" || sparseUInt(5u) != "other") {
        return "fail-sparse"
    }
    if (highDenseUInt(HIGH_BIT) != "h0" || highDenseUInt(HIGH_BIT_PLUS_ONE) != "h1" || highDenseUInt(HIGH_BIT_PLUS_TWO) != "h2" || highDenseUInt(0u) != "other") {
        return "fail-high-dense"
    }
    if (multiKeyUInt(0u) != "small" || multiKeyUInt(HIGH_BIT) != "edge" || multiKeyUInt(3u) != "other") {
        return "fail-multi"
    }
    if (callSubjectUInt() != "one") {
        return "fail-call"
    }
    val nonSwitch = nonSwitchUnsignedAndNullable(200u.toUByte(), 40000u.toUShort(), 9223372036854775808UL, null)
    if (nonSwitch != "b200:s40k:lhigh:nnull") {
        return "fail-non-switch:$nonSwitch"
    }
    return "OK"
}

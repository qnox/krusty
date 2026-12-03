// PLATFORM-SPECIFIC: the functions come from the Kotlin/Native stdlib.
// MODULE: main
// FILE: UncheckedArrays.kt
@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

import kotlin.internal.dtoa.doubleArrayGetUnsafe
import kotlin.internal.dtoa.doubleArraySetUnsafe
import kotlin.internal.dtoa.intArrayGetUnsafe
import kotlin.internal.dtoa.intArraySetUnsafe
import kotlin.internal.dtoa.longArrayGetUnsafe
import kotlin.internal.dtoa.longArraySetUnsafe

fun box(): String {
    val ints = intArrayOf(11, 12, 13)
    val longs = longArrayOf(21L, 22L, 23L)
    val doubles = doubleArrayOf(31.5, 32.5, 33.5)
    intArraySetUnsafe(ints, 1, -7)
    longArraySetUnsafe(longs, 1, 0x100000005L)
    doubleArraySetUnsafe(doubles, 1, -1.25)
    if (intArrayGetUnsafe(ints, 1) != -7 || ints[0] != 11 || ints[2] != 13) return "Int"
    if (longArrayGetUnsafe(longs, 1) != 0x100000005L || longs[0] != 21L || longs[2] != 23L) return "Long"
    if (doubleArrayGetUnsafe(doubles, 1) != -1.25 || doubles[0] != 31.5 || doubles[2] != 33.5) return "Double"
    try {
        return "unchecked ordinary load: ${ints[ints.size]}"
    } catch (_: IndexOutOfBoundsException) {
    }
    try {
        doubles[-1] = 9.0
        return "unchecked ordinary store"
    } catch (_: IndexOutOfBoundsException) {
    }
    return "OK"
}

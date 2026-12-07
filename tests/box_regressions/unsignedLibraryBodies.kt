@file:OptIn(ExperimentalUnsignedTypes::class)

// Library members of the unsigned types whose bodies read an unsigned constant, an unsigned
// array's storage, or the unsigned range operators: each is lowered from the library's own body on
// targets that carry the unsigned types themselves.
fun box(): String {
    val u = uintArrayOf(4294967295u, 1u)
    if (u.isEmpty() || !UIntArray(0).isEmpty()) return "fail isEmpty"
    if (u.reversed().toString() != "[1, 4294967295]") return "fail reversed: ${u.reversed()}"
    if (ulongArrayOf(18446744073709551615uL).toList().toString() != "[18446744073709551615]") {
        return "fail ULong toList"
    }
    val indexed = u.withIndex().toList().toString()
    if (indexed != "[IndexedValue(index=0, value=4294967295), IndexedValue(index=1, value=1)]") {
        return "fail withIndex: $indexed"
    }

    var sum = 0u
    for (i in 0u until 4u) sum += i
    if (sum != 6u) return "fail until: $sum"
    val empty = 5u until 5u
    if (!empty.isEmpty() || (4294967294u until 4294967295u).count() != 1) return "fail until bounds"
    if ((0uL until 3uL).last != 2uL) return "fail ULong until"

    if ((-1.5).toUInt() != 0u) return "fail negative"
    if (3.9.toUInt() != 3u) return "fail fraction"
    if (3e9.toUInt() != 3000000000u) return "fail above Int.MAX_VALUE: ${3e9.toUInt()}"
    if (1e20.toUInt() != UInt.MAX_VALUE) return "fail saturation"
    if (Double.NaN.toUInt() != 0u) return "fail NaN"
    if (1e30.toULong() != ULong.MAX_VALUE) return "fail ULong saturation"
    return "OK"
}

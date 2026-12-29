// A bitwise or shift result of an unsigned type is a value of that type: compared with a
// reference it goes through `equals-impl`, and boxed for the other side through `box-impl`.
fun uint(): String {
    val p: UInt = 5u
    val q: Any = 5u
    val z: Any = 0u
    if (p.and(7u) != q || q != p.and(7u)) return "uint and"
    if (p.or(0u) != q || p.xor(0u) != q) return "uint or/xor"
    if ((p shl 0) != q || (p shr 0) != q) return "uint shift"
    if (p.inv().inv() != q || q != p.inv().inv()) return "uint inv"
    if (p.and(0u) != z) return "uint zero"
    return "OK"
}

fun ulong(): String {
    val p: ULong = 5uL
    val q: Any = 5uL
    if (p.and(7uL) != q || q != p.and(7uL)) return "ulong and"
    if (p.or(0uL) != q || p.xor(0uL) != q) return "ulong or/xor"
    if ((p shl 0) != q || (p shr 0) != q) return "ulong shift"
    if (p.inv().inv() != q) return "ulong inv"
    return "OK"
}

fun ubyte(): String {
    val p: UByte = 5u
    val q: Any = p
    if (p.and(7u) != q || q != p.and(7u)) return "ubyte and"
    if (p.or(0u) != q || p.xor(0u) != q) return "ubyte or/xor"
    if (p.inv().inv() != q) return "ubyte inv"
    return "OK"
}

fun ushort(): String {
    val p: UShort = 5u
    val q: Any = p
    if (p.and(7u) != q || q != p.and(7u)) return "ushort and"
    if (p.or(0u) != q || p.xor(0u) != q) return "ushort or/xor"
    if (p.inv().inv() != q) return "ushort inv"
    return "OK"
}

fun otherReferences(): String {
    val p: UInt = 5u
    val c: Comparable<UInt> = 5u
    val n: Any? = 5u
    val text: Any = "5"
    if (p.and(7u) != c || p.or(0u) != n) return "other reference"
    if (p.and(7u) == text || text == p.xor(0u)) return "unrelated reference"
    if (p.and(7u) != p.or(0u)) return "two computed values"
    return "OK"
}

fun box(): String {
    for (result in listOf(uint(), ulong(), ubyte(), ushort(), otherReferences())) if (result != "OK") return result
    return "OK"
}

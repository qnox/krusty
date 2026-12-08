// Every unsigned array is a `Collection` of its unsigned element. Read through the interface, each
// width answers the size, emptiness, membership, `containsAll` over another collection, a walk,
// and the copy a list makes of it, as its direct members do.
@file:OptIn(ExperimentalUnsignedTypes::class)

fun <T> describe(c: Collection<T>, present: T, absent: T): String {
    val walked = ArrayList<T>()
    for (x in c) walked.add(x)
    val copy = ArrayList<T>(c)
    return "${c.size} ${c.isEmpty()} ${c.contains(present)} ${c.contains(absent)} " +
        "${c.containsAll(listOf(present))} ${c.containsAll(listOf(present, absent))} $walked $copy"
}

fun box(): String {
    val c: Collection<UInt> = uintArrayOf(4U, 5U)
    val none: Collection<UInt> = uintArrayOf()
    if (c.size != 2 || none.size != 0) return "size"
    if (c.isEmpty() || !none.isEmpty()) return "isEmpty"
    if (!c.contains(5U) || c.contains(6U)) return "contains"
    if (!c.containsAll(listOf(4U, 5U)) || c.containsAll(listOf(4U, 6U))) return "containsAll"
    var sum = 0U
    for (x in c) sum += x
    if (sum != 9U) return "walk $sum"
    val copy = ArrayList<UInt>(c)
    if (copy.size != 2 || copy[0] != 4U || copy[1] != 5U) return "copy $copy"

    val bytes = describe(ubyteArrayOf(7U, 200U), 200.toUByte(), 1.toUByte())
    if (bytes != "2 false true false true false [7, 200] [7, 200]") return "ubyte $bytes"
    val shorts = describe(ushortArrayOf(65535U), 65535.toUShort(), 2.toUShort())
    if (shorts != "1 false true false true false [65535] [65535]") return "ushort $shorts"
    val ints = describe(uintArrayOf(1U, 4000000000U), 4000000000U, 3U)
    if (ints != "2 false true false true false [1, 4000000000] [1, 4000000000]") return "uint $ints"
    val longs = describe(ulongArrayOf(18446744073709551615UL), 18446744073709551615UL, 0UL)
    if (longs != "1 false true false true false [18446744073709551615] [18446744073709551615]") {
        return "ulong $longs"
    }
    val empty = describe(ULongArray(0), 1UL, 2UL)
    if (empty != "0 true false false false false [] []") return "empty $empty"
    return "OK"
}

// An unsigned array read as a `Collection<UInt>` answers the members a program calls through the
// interface: size, emptiness, membership, a walk, and the copy a list makes of it.
@file:OptIn(ExperimentalUnsignedTypes::class)

fun box(): String {
    val c: Collection<UInt> = uintArrayOf(4U, 5U)
    val none: Collection<UInt> = UIntArray(0)
    if (c.size != 2 || none.size != 0) return "size"
    if (c.isEmpty() || !none.isEmpty()) return "isEmpty"
    if (!c.contains(5U) || c.contains(6U)) return "contains"
    if (!c.containsAll(listOf(4U, 5U)) || c.containsAll(listOf(4U, 6U))) return "containsAll"
    var sum = 0U
    for (x in c) sum += x
    if (sum != 9U) return "walk $sum"
    val copy = ArrayList<UInt>(c)
    if (copy.size != 2 || copy[0] != 4U || copy[1] != 5U) return "copy $copy"
    return "OK"
}

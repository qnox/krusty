// An unsigned array is a `Collection` of its element type. Read as one (a parameter, a local of
// the interface type), its `size` answers through the array object itself.
@file:OptIn(ExperimentalUnsignedTypes::class)

fun sizeOf(c: Collection<UInt>): Int = c.size

fun box(): String {
    if (sizeOf(uintArrayOf(1U, 2U, 3U)) != 3) return "uint ${sizeOf(uintArrayOf(1U, 2U, 3U))}"
    if (sizeOf(uintArrayOf()) != 0) return "empty"
    val bytes: Collection<UByte> = ubyteArrayOf(1U, 2U)
    if (bytes.size != 2) return "ubyte ${bytes.size}"
    val shorts: Collection<UShort> = ushortArrayOf(1U, 2U, 3U, 4U)
    if (shorts.size != 4) return "ushort ${shorts.size}"
    val longs: Collection<ULong> = ulongArrayOf(1UL)
    if (longs.size != 1) return "ulong ${longs.size}"
    return "OK"
}

// `withIndex()` of an unsigned array hands its iterator over in a lambda of the library. The array
// is a value class, so the lambda calls the member itself; nothing else here names it.
@file:OptIn(ExperimentalUnsignedTypes::class)

fun <T> walk(indexed: Iterable<IndexedValue<T>>): String {
    val iterator = indexed.iterator()
    var text = ""
    while (iterator.hasNext()) {
        val (index, value) = iterator.next()
        text += "$index:$value "
    }
    return text
}

fun box(): String {
    val ints = walk(uintArrayOf(7u, 4294967295u).withIndex())
    if (ints != "0:7 1:4294967295 ") return "fail UIntArray: $ints"
    val longs = walk(ulongArrayOf(18446744073709551615uL).withIndex())
    if (longs != "0:18446744073709551615 ") return "fail ULongArray: $longs"
    val shorts = walk(ushortArrayOf(65535u).withIndex())
    if (shorts != "0:65535 ") return "fail UShortArray: $shorts"
    val bytes = walk(ubyteArrayOf(255u, 1u).withIndex())
    if (bytes != "0:255 1:1 ") return "fail UByteArray: $bytes"
    if (walk(uintArrayOf().withIndex()) != "") return "fail empty"
    return "OK"
}

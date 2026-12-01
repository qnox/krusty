// An unsigned array is a `Collection` of its unsigned element. A call through `Collection` or
// `Iterable`, a type test against either, and the library functions built on them (`reversed`,
// `toList`) reach the array through the same object as its direct members.
@file:OptIn(ExperimentalUnsignedTypes::class)

fun size(c: Collection<UInt>): Int = c.size
fun empty(c: Collection<UInt>): Boolean = c.isEmpty()
fun has(c: Collection<UInt>, x: UInt): Boolean = c.contains(x)
fun sum(i: Iterable<UInt>): UInt {
    var total = 0u
    for (x in i) total += x
    return total
}
fun isCollection(a: Any): Boolean = a is Collection<*>
fun isIterable(a: Any): Boolean = a is Iterable<*>

fun box(): String {
    val ints = uintArrayOf(1u, 2u, 4000000000u)
    val bytes = ubyteArrayOf(7u, 200u)
    val texts = listOf(
        size(ints).toString(),
        size(UIntArray(0)).toString(),
        empty(ints).toString(),
        empty(UIntArray(0)).toString(),
        has(ints, 2u).toString(),
        has(ints, 3u).toString(),
        sum(ints).toString(),
        sum(bytes.map { it.toUInt() }).toString(),
        isCollection(ints).toString(),
        isIterable(bytes).toString(),
        isCollection(intArrayOf(1)).toString(),
        ints.reversed().toString(),
        bytes.toList().toString(),
        (ints as Collection<UInt>).iterator().next().toString(),
    ).joinToString(",")
    val expected = "3,0,false,true,true,false,4000000003,207,true,true,false," +
        "[4000000000, 2, 1],[7, 200],1"
    return if (texts == expected) "OK" else texts
}

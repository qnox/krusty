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
fun first(c: Collection<UInt>): UInt = c.iterator().next()
fun isCollection(a: Any): Boolean = a is Collection<*>
fun isIterable(a: Any): Boolean = a is Iterable<*>

fun box(): String {
    val ints = uintArrayOf(1u, 2u, 4000000000u)
    val bytes = ubyteArrayOf(7u, 200u)
    val texts = ArrayList<String>()
    texts.add(size(ints).toString())
    texts.add(size(UIntArray(0)).toString())
    texts.add(empty(ints).toString())
    texts.add(empty(UIntArray(0)).toString())
    texts.add(has(ints, 2u).toString())
    texts.add(has(ints, 3u).toString())
    texts.add(sum(ints).toString())
    texts.add(sum(listOf(7u, 200u)).toString())
    texts.add(isCollection(ints).toString())
    texts.add(isIterable(bytes).toString())
    texts.add(isCollection(intArrayOf(1)).toString())
    texts.add(ints.reversed().toString())
    texts.add(bytes.toList().toString())
    texts.add(first(ints).toString())
    val joined = texts.joinToString(",")
    val expected = "3,0,false,true,true,false,4000000003,207,true,true,false," +
        "[4000000000, 2, 1],[7, 200],1"
    return if (joined == expected) "OK" else joined
}

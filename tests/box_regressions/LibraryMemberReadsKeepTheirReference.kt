// WITH_STDLIB
// An element of a `List<Int>` read where a reference is wanted stays the reference the list holds:
// it is not unboxed to an `Int` and boxed again.
fun asInt(l: List<Int>): Int = l[0]
fun asNullableInt(l: List<Int>): Int? = l[0]
fun asAny(l: List<Int>): Any = l[0]
fun asNumber(l: List<Int>): Number = l[0]
fun asComparable(l: List<Int>): Comparable<Int> = l[0]
fun asNullableAny(l: List<Int>): Any? = l[0]
fun toAny(l: List<Int>, f: (Any) -> Unit) = f(l[0])
fun toNullableAny(l: List<Int>, f: (Any?) -> Unit) = f(l[0])
fun toNullableInt(l: List<Int>, f: (Int?) -> Unit) = f(l[0])
fun stored(l: List<Int>): Int? {
    val x: Int? = l[0]
    return x
}
fun storedAsBounds(l: List<Int>): String {
    val x: Any = l[0]
    val y: Number = l[1]
    val z: Comparable<Int> = l[0]
    return "$x$y$z"
}
fun templated(l: List<Int>) = "${l[0]}"
fun equalsOne(l: List<Int>): Boolean = l[0].equals(1)
fun fromMap(m: Map<String, Int>): Any? = m["a"]
fun firstOfPair(p: Pair<Int, Long>): Any = p.first
fun secondOfPair(p: Pair<Int, Long>): Number = p.second
fun fromIterator(i: Iterator<Int>): Any = i.next()
fun asserted(l: List<Int?>): Any = l[0]!!
fun aChar(l: List<Char>): Any = l[0]
fun aBoolean(l: List<Boolean>): Any = l[0]
fun aByte(l: List<Byte>): Number = l[0]

fun box(): String {
    val l = listOf(1, 2)
    val seen = mutableListOf<Any?>()
    toAny(l) { seen.add(it) }
    toNullableAny(l) { seen.add(it) }
    toNullableInt(l) { seen.add(it) }
    val answers = listOf(
        asInt(l), asNullableInt(l), asAny(l), asNumber(l), asComparable(l), asNullableAny(l),
        stored(l), storedAsBounds(l), templated(l), equalsOne(l), fromMap(mapOf("a" to 3)),
        firstOfPair(4 to 5L), secondOfPair(4 to 5L), fromIterator(l.iterator()),
        asserted(listOf<Int?>(6)), aChar(listOf('c')), aBoolean(listOf(true)),
        aByte(listOf(7.toByte())),
    )
    val expected = listOf<Any?>(1, 1, 1, 1, 1, 1, 1, "121", "1", true, 3, 4, 5L, 1, 6, 'c', true, 7.toByte())
    if (answers != expected) return "answers $answers"
    return if (seen == listOf<Any?>(1, 1, 1)) "OK" else "seen $seen"
}

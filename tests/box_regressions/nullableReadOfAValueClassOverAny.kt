// A value class over `Any` is stored as an `Object`, the type a generic call returns too. A call
// that may return `null` hands over the box, which is opened once.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Anything(val value: Any)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Of<T : Any>(val value: T)

fun fromMap(map: Map<Anything, Anything>, key: Anything): Anything? = map[key]

fun fromList(list: List<Anything>): Anything? = list.firstOrNull()

fun fromListWithReturn(list: List<Anything>, first: Boolean): Anything? {
    if (first) return list.firstOrNull()
    return list.lastOrNull()
}

fun applied(list: List<Of<String>>): Of<String>? = list.firstOrNull()

fun orElse(list: List<Anything>, other: Anything): Anything = list.firstOrNull() ?: other

fun box(): String {
    val a = Anything("a")
    val b = Anything("b")
    if (fromMap(mapOf(a to b), a) != b) return "map"
    if (fromMap(mapOf(a to b), b) != null) return "missing key"
    if (fromList(listOf(a, b)) != a) return "list"
    if (fromList(listOf()) != null) return "empty list"
    if (fromListWithReturn(listOf(a, b), true) != a) return "first"
    if (fromListWithReturn(listOf(a, b), false) != b) return "last"
    if (applied(listOf(Of("x")))?.value != "x") return "applied"
    if (orElse(listOf(), b) != b) return "other"
    if (orElse(listOf(a), b) != a) return "no other"
    return "OK"
}

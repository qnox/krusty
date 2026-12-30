// A range check on a value of a nullable scalar-bounded type parameter keeps the boxed value in
// its temporary.
fun <T : Int?> added(x: T): Int = if (x != null) x + 1 else 0

fun <T : Int?> contained(x: T): Boolean = x != null && x in 1..3

fun <T : Long?> containedLong(x: T): Boolean = x != null && x in 1L..3L

fun <T : Char?> containedChar(x: T): Boolean = x != null && x in 'a'..'c'

fun <T : UInt?> containedUnsigned(x: T): Boolean = x != null && x in 1u..3u

fun <T : Int?> first(l: List<T & Any>) = l[0] + l[1]

fun box(): String {
    if (first(listOf(1, 2)) != 3) return "list"
    if (added(2) != 3) return "arithmetic"
    if (!contained(2) || contained(4) || contained(null)) return "int"
    if (!containedLong(2L) || containedLong(4L)) return "long"
    if (!containedChar('b') || containedChar('d')) return "char"
    if (!containedUnsigned(2u) || containedUnsigned(4u)) return "unsigned"
    return "OK"
}

// `compareTo` on a receiver typed by a type parameter bounded by a builtin scalar selects that
// scalar's declaration, so it compares as the declaring scalar.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped<T : Int>(val x: T) : Comparable<Wrapped<T>> {
    override fun compareTo(other: Wrapped<T>): Int = x.compareTo(other.x)
}

fun <T : Int> order(a: T, b: T): Int = a.compareTo(b)

fun box(): String {
    if (Wrapped(1).compareTo(Wrapped(2)) >= 0) return "fail wrapped"
    if (order(3, 3) != 0) return "fail equal"
    if (order(5, 4) <= 0) return "fail greater"
    return "OK"
}

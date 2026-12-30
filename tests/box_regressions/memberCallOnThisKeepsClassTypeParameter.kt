// A member called on `this` inside its own generic class keeps the class's type parameter fixed:
// the value argument (a SAM constructor completed from the parameter it fills) does not reopen it.
class Sorter<T>(val items: List<T>) {
    fun sorted(order: Comparator<in T>): List<T> = items.sortedWith(order)
    fun byKey(key: (T) -> Int): List<T> = sorted(Comparator { a, b -> key(a) - key(b) })
}

class Bounded<T : Any>(val items: List<T>) {
    fun sorted(order: Comparator<in T>): List<T> = items.sortedWith(order)
    fun byKey(key: (T) -> Int): List<T> = sorted(Comparator { a, b -> key(a) - key(b) })
}

fun box(): String {
    val loose = Sorter(listOf("ccc", "a", "bb")).byKey { it.length }
    if (loose != listOf("a", "bb", "ccc")) return "loose $loose"
    val bounded = Bounded(listOf("ccc", "a", "bb")).byKey { -it.length }
    if (bounded != listOf("ccc", "bb", "a")) return "bounded $bounded"
    return "OK"
}

// FILE: declarations.kt
// A callable reference to a member of a class of another file that delegates a collection of value
// classes over Int takes the element as the class's own member does.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

open class Counts(counts: MutableList<Count>) : MutableList<Count> by counts

// FILE: main.kt
fun box(): String {
    val counts = Counts(mutableListOf(Count(4), Count(5)))
    val remove: (Count) -> Boolean = counts::remove
    if (!remove(Count(4)) || remove(Count(4))) return "bound remove"
    val contains: (Counts, Count) -> Boolean = Counts::contains
    if (!contains(counts, Count(5)) || contains(counts, Count(4))) return "contains"
    val unbound: (Counts, Count) -> Boolean = Counts::remove
    return if (unbound(counts, Count(5)) && counts.isEmpty()) "OK" else "remove"
}

// FILE: declarations.kt
// A class that delegates a collection of value classes over Int is called from another file as its
// own members take the element: removing takes a box, every other member the carrier.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Size(val value: UInt)

open class Counts(counts: MutableList<Count>) : MutableList<Count> by counts

class Keys(keys: MutableSet<Count>) : MutableSet<Count> by keys

class Sizes(sizes: MutableCollection<Size>) : MutableCollection<Size> by sizes

// FILE: main.kt
fun remove(counts: Counts, count: Count): Boolean = counts.remove(count)

fun remove(keys: Keys, count: Count): Boolean = keys.remove(count)

fun remove(sizes: Sizes, size: Size): Boolean = sizes.remove(size)

fun box(): String {
    val counts = Counts(mutableListOf(Count(4), Count(5)))
    if (!remove(counts, Count(4)) || remove(counts, Count(4)) || counts.size != 1) return "list"
    if (Count(5) !in counts || counts.indexOf(Count(5)) != 0) return "contains"
    val keys = Keys(mutableSetOf(Count(4)))
    if (remove(keys, Count(5)) || !remove(keys, Count(4))) return "set"
    return if (remove(Sizes(mutableListOf(Size(4u))), Size(4u))) "OK" else "collection"
}

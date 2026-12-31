// Kotlin promises no identity for a boxed number. kotlinc-native's expanded `filter` stores the box
// it read from the receiver; krusty's Native runtime reads the number and boxes it again for the
// destination.
fun same(a: Any?, b: Any?): String = if (a === b) "same box" else "new box"

// The boxes are compared as the `Any` the collections hold, so nothing opens one on the way.
fun filtered(): String {
    val from: Set<Double> = linkedSetOf(1.5, 2.5)
    val to: List<Double> = from.filter { it > 0.0 }
    val held: Collection<Any> = from
    val kept: List<Any> = to
    return same(held.first(), kept[0])
}

fun box(): String = filtered()

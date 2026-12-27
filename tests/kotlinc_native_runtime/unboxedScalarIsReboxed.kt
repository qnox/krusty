// Kotlin promises no identity for a boxed scalar. kotlinc-native boxes a scalar again each time one
// is stored into a generic position, even when it was just read out of a box; krusty's Native
// runtime hands back the box it read. Only a scalar a primitive-typed declaration held is boxed
// again: a generic result handed straight to a generic position keeps its box on both.
fun sameBoxAfterRead(original: Any): String {
    val number: Int = original as Int
    val again: Any = number
    return if (again === original) "same box" else "new box"
}

fun sameBoxThroughList(): String {
    val source = ArrayList<Any>()
    source.add(1000)
    val sink = ArrayList<Any>()
    for (element in source) {
        val number = element as Int
        sink.add(number)
    }
    return if (sink[0] === source[0]) "same box" else "new box"
}

fun same(a: Any?, b: Any?): String = if (a === b) "same box" else "new box"

fun filtered(): String {
    val from: Set<Double> = linkedSetOf(1.5, 2.5)
    val to = from.filter { it > 0.0 }
    return same(from.first(), to.first())
}

fun filteredTo(): String {
    val from: Set<Double> = linkedSetOf(1.5, 2.5)
    val to = from.filterTo(LinkedHashSet<Double>()) { it > 0.0 }
    return same(from.first(), to.first())
}

fun mapped(): String {
    val from: List<Long> = arrayListOf(1000L, 2000L)
    val to = from.map { it }
    return same(from[0], to[0])
}

fun box(): String =
    sameBoxAfterRead(1000) + "; " + sameBoxThroughList() + "; filter " + filtered() +
        "; filterTo " + filteredTo() + "; map " + mapped()

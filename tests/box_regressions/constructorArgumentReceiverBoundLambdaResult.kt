// The class formal `E` is inferred from an argument whose own formal `T` is bound by its receiver,
// not completed by the lambda: `keep`'s `T` is the receiver's `Long` before the predicate runs.
class Bag<E>(val items: Collection<E>)

class Queue<E>(initial: Collection<E>) {
    private val items = ArrayList(initial)
    fun isNotEmpty() = items.isNotEmpty()
    fun removeFirst(): E = items.removeAt(0)
    operator fun plusAssign(item: E) {
        items.add(item)
    }
}

fun <T> Iterable<T>.keep(predicate: (T) -> Boolean): List<T> {
    val kept = ArrayList<T>()
    for (item in this) {
        if (predicate(item)) kept.add(item)
    }
    return kept
}

fun reach(successors: Map<Long, List<Long>>, excluded: Long): Set<Long> {
    val reached = mutableSetOf<Long>()
    val toVisit = Queue(successors.getValue(0L).keep { it != excluded })
    while (toVisit.isNotEmpty()) {
        val id = toVisit.removeFirst()
        if (!reached.add(id)) {
            continue
        }
        successors.getValue(id).forEach { next ->
            if (next != excluded && next !in reached) {
                toVisit += next
            }
        }
    }
    return reached
}

fun box(): String {
    val graph = mapOf(0L to listOf(1L, 2L), 1L to listOf(3L), 2L to listOf(3L), 3L to listOf())
    if (reach(graph, 2L) != setOf(1L, 3L)) return "reach=${reach(graph, 2L)}"
    val bag = Bag(listOf(1L, 2L, 3L).keep { it > 1L })
    return if (bag.items.sum() == 5L) "OK" else "sum=${bag.items.sum()}"
}

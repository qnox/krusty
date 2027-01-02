@JvmInline
value class Count(val n: Int)

@JvmInline
value class Label(val text: String)

fun <T : Count> highest(all: List<T>) = all.maxOf { it.n }

fun <T : Count> total(all: List<T>): Int {
    var sum = 0
    all.forEach { sum += it.n }
    return sum
}

fun <T : Count> scoped(one: T) = one.let { it.n }

fun <T : Count> ran(one: T) = one.run { n }

fun <T : Count> withOne(one: T) = with(one) { n }

fun <T : Count> applied(one: T) = one.apply { println(n) }.n

fun <T : Label> texts(all: List<T>) = all.map { it.text }

inline fun <E> first(all: List<E>, read: (E) -> Int): Int = read(all[0])

fun <T : Count> own(all: List<T>) = first(all) { it.n }

fun attempt(read: () -> Any): String =
    try {
        read().toString()
    } catch (e: ClassCastException) {
        "CCE"
    }

fun box(): String {
    val counts = listOf(Count(1), Count(5))
    val labels = listOf(Label("a"), Label("b"))
    return listOf(
        attempt { highest(counts) },
        attempt { total(counts) },
        attempt { scoped(Count(7)) },
        attempt { ran(Count(2)) },
        attempt { withOne(Count(3)) },
        attempt { applied(Count(4)) },
        attempt { texts(labels) },
        attempt { own(counts) },
    ).joinToString(" ")
}

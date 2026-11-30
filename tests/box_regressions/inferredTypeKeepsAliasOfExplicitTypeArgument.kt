// A declaration whose type is inferred from a call keeps, in its metadata, the typealias an explicit
// type argument was written through, at every place the callee's result mentions that type
// parameter, as kotlinc's abbreviated types do.
typealias Handler<T> = (String) -> T
typealias Names = List<String>

fun <T> same(value: T): T = value

class Source {
    fun <T> values(): List<T> = emptyList()
}

class Registry {
    val handlers = mutableListOf<Handler<Int>>()
    val frozen = listOf<Handler<Int>>()
    val slots = arrayOfNulls<Handler<Int>>(2)
    val byName = mapOf<String, Handler<Int>>()
    val both = Pair<Handler<Int>, Names>({ it.length }, listOf("x"))
    val echoed = same<Handler<Int>>({ it.length + 1 })

    val source: Source? = Source()
    val viaSafeCall = source?.values<Handler<Int>>()

    fun fresh() = mutableListOf<Names>()

    val fallback = source?.values<Handler<Int>>() ?: source!!.values<Handler<Int>>()
    val forced = source!!.values<Handler<Int>>()
}

fun box(): String {
    val registry = Registry()
    registry.handlers.add { it.length }
    if (registry.handlers.single()("abc") != 3) return "handlers"
    if (registry.frozen.isNotEmpty()) return "frozen"
    if (registry.slots.size != 2) return "slots"
    if (registry.byName.isNotEmpty()) return "byName"
    if (registry.both.first("ab") != 2 || registry.both.second != listOf("x")) return "both"
    if (registry.echoed("ab") != 3) return "echoed"
    if (registry.viaSafeCall?.isEmpty() != true) return "safe call"
    if (registry.fallback.isNotEmpty() || registry.forced.isNotEmpty()) return "elvis or bang"
    val names = registry.fresh()
    names.add(listOf("a"))
    if (names.single() != listOf("a")) return "fresh"
    return "OK"
}

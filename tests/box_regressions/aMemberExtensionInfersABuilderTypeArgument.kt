// A member extension selected on a builder's receiver, whether called, read, written or used as an
// operator, constrains the builder's type argument.
class Sink<T> {
    private val items = mutableListOf<T>()
    fun put(item: T) { items.add(item) }
    fun items(): List<T> = items
}

fun <T> build(block: Sink<T>.() -> Unit): Sink<T> {
    val sink = Sink<T>()
    sink.block()
    return sink
}

class Frames {
    private var seen = ""

    private fun Sink<String>.frames() = put("f")

    private val Sink<String>.marked: Int
        get() { put("m"); return 1 }

    private suspend fun SequenceScope<String>.yieldFrames(frame: String) {
        yield(frame)
        yield(frame)
    }

    fun called(): List<String> = build { frames() }.items()

    fun explicit(): List<String> = build { this.frames() }.items()

    fun read(): List<String> = build { marked }.items()

    fun yielded(): List<String> = sequence { yieldFrames("y") }.toList()

    fun listed(): Int {
        val list = buildList { mark() }
        seen = list[0]
        return list.size
    }

    private fun MutableList<String>.mark() { add("k") }

    private operator fun Sink<Double>.plusAssign(amount: Double) = put(amount)

    private fun <E : Any> Sink<List<E>>.many(element: E) = put(listOf(element))

    private var Sink<Long>.weight: Long
        get() = 1L
        set(value) { put(value) }

    fun added(): List<Double> = build { this += 1.5 }.items()

    fun nested(): List<List<String>> = build { many("x") }.items()

    fun written(): List<Long> = build { this.weight = 3L }.items()

    // With no declared type, signature inference selects the same extensions.
    fun inferredCall() = build { frames() }

    fun inferredRead() = build { marked }

    fun inferredOperator() = build { this += 1.5 }.items()

    fun inferredNested() = build { many("x") }.items()

    fun inferredUse(): Boolean {
        val called: Sink<String> = inferredCall()
        val read: Sink<String> = inferredRead()
        val added: List<Double> = inferredOperator()
        val nested: List<List<String>> = inferredNested()
        return called.items() == listOf("f") && read.items() == listOf("m") &&
            added == listOf(1.5) && nested == listOf(listOf("x"))
    }

    fun last() = seen
}

fun box(): String {
    val frames = Frames()
    val result = frames.called() + frames.explicit() + frames.read() + frames.yielded()
    if (result != listOf("f", "f", "m", "y", "y")) return "$result"
    if (frames.listed() != 1 || frames.last() != "k") return frames.last()
    if (frames.added() != listOf(1.5) || frames.written() != listOf(3L)) return "operator or write"
    if (frames.nested() != listOf(listOf("x"))) return frames.nested().toString()
    if (!frames.inferredUse()) return "inferred"
    return "OK"
}

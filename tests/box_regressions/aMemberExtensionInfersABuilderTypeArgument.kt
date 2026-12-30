// A member extension called or read on a builder's receiver constrains the builder's type argument.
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

    fun last() = seen
}

fun box(): String {
    val frames = Frames()
    val result = frames.called() + frames.explicit() + frames.read() + frames.yielded()
    if (result != listOf("f", "f", "m", "y", "y")) return "$result"
    if (frames.listed() != 1 || frames.last() != "k") return frames.last()
    return "OK"
}

// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the line rows of the implicit not-null check are JVM bytecode.

import java.util.Collections

class Config(val label: String?)

class Sink {
    var last = ""

    fun put(value: String): Sink {
        last = value
        return this
    }
}

class Filter(private val config: Config) {
    fun droppedValue(sink: Sink, mode: Int): List<String> =
        when (mode) {
            0 -> {
                config.label?.let { sink.put(it) }
                Collections.singletonList("zero")
            }

            1 -> {
                config.label?.let { sink.last = it }
                Collections.singletonList("one")
            }

            2 -> {
                sink.put("two")
                Collections.singletonList(sink.last)
            }

            else -> {
                config.label?.let {
                    sink.put(it)
                }
                Collections.singletonList("other")
            }
        }

    // The statement starts two lines above its outermost selector.
    fun droppedChain(sink: Sink): List<String> =
        when (0) {
            else -> {
                config.label
                    ?.let { sink.put(it) }
                    ?.last
                Collections.singletonList("chain")
            }
        }
}

fun box(): String {
    val sink = Sink()
    val filter = Filter(Config("x"))
    if (filter.droppedValue(sink, 0) != listOf("zero") || sink.last != "x") return "zero"
    if (filter.droppedValue(sink, 1) != listOf("one")) return "one"
    if (filter.droppedValue(sink, 2) != listOf("two")) return "two"
    if (filter.droppedValue(sink, 3) != listOf("other")) return "other"
    if (filter.droppedChain(sink) != listOf("chain")) return "chain"
    if (Filter(Config(null)).droppedValue(Sink(), 0) != listOf("zero")) return "null"
    return "OK"
}

// A library's private reified inline function hands a lambda to a function that is not inline; the
// lambda calls another reified inline function, so it checks the type each call names. Each call
// of the outer function runs with its own type argument. The lambda also calls a reified inline
// function that checks nothing, which the copy of the lambda expands too.
// MODULE: lib
package lib

sealed interface Slot {
    class Read : Slot
    class Write : Slot
    object Empty : Slot
}

fun later(block: () -> Unit) {
    block()
}

class Channel {
    private var current: Slot = Slot.Empty
    var seen = ""
    var marks = ""

    private inline fun <reified T : Slot> trySuspend(slot: T, report: (String) -> Unit) {
        val previous = current
        current = slot
        when (previous) {
            is T -> report("same")
            else -> report("replaced")
        }
    }

    private inline fun <reified T : Slot> mark(): String = "m"

    private inline fun <reified T : Slot> sleepWhile(
        noinline create: () -> T,
        noinline report: (String) -> Unit,
    ) {
        later {
            trySuspend(create(), report)
            marks += mark<T>()
        }
    }

    fun run() {
        sleepWhile({ Slot.Read() }) { seen += "r=$it " }
        sleepWhile({ Slot.Write() }) { seen += "w=$it " }
        sleepWhile({ Slot.Write() }) { seen += "w=$it " }
    }
}

inline fun twice(block: () -> Unit) {
    block()
    block()
}

// An inline function that calls the block twice copies its lambda twice, and both copies name the
// declaration's type parameter until each one is specialized.
inline fun <reified T> countTwice(value: Any): Int {
    val hits = StringBuilder()
    twice { later { if (value is T) hits.append('x') } }
    return hits.length
}

// MODULE: main(lib)
import lib.*

fun box(): String {
    val channel = Channel()
    channel.run()
    val counts = "${countTwice<String>("a")}${countTwice<Int>("a")}"
    return if (channel.seen == "r=replaced w=replaced w=same " && channel.marks == "mmm" && counts == "20") "OK"
    else "FAIL " + channel.seen + channel.marks + counts
}

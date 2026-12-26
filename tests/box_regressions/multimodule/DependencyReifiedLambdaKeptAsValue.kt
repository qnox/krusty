// A library's private reified inline function hands a lambda to a function that is not inline; the
// lambda calls another reified inline function, so it checks the type each call names. Each call
// of the outer function runs with its own type argument.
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

    private inline fun <reified T : Slot> trySuspend(slot: T, report: (String) -> Unit) {
        val previous = current
        current = slot
        when (previous) {
            is T -> report("same")
            else -> report("replaced")
        }
    }

    private inline fun <reified T : Slot> sleepWhile(
        noinline create: () -> T,
        noinline report: (String) -> Unit,
    ) {
        later { trySuspend(create(), report) }
    }

    fun run() {
        sleepWhile({ Slot.Read() }) { seen += "r=$it " }
        sleepWhile({ Slot.Write() }) { seen += "w=$it " }
        sleepWhile({ Slot.Write() }) { seen += "w=$it " }
    }
}

// MODULE: main(lib)
import lib.*

fun box(): String {
    val channel = Channel()
    channel.run()
    return if (channel.seen == "r=replaced w=replaced w=same ") "OK" else "FAIL " + channel.seen
}

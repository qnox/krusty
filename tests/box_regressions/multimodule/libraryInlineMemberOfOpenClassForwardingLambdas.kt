// A library body calls an inline member of an open class and leaves its function-typed parameters
// to their defaults, passing the lambdas it received on to it, from inside another inline member
// that forwards its own lambdas and discards the rest. The call expands the member's body and
// dispatches through no table slot, as a call that leaves nothing to a default does.

// MODULE: lib
// FILE: Library.kt
package fixture

open class Channel {
    var sent = 0

    inline fun <R> send(
        value: Int,
        onBuffered: () -> R,
        onSuspend: (Int) -> R,
        onClosed: () -> R,
        onNoWaiter: (Int, Int) -> R,
        limit: Int = 3,
    ): R {
        var index = value
        while (true) {
            when (index) {
                0 -> return onBuffered()
                1 -> return onSuspend(index)
                2 -> return onClosed()
                limit -> return onNoWaiter(index, value)
            }
            index++
        }
    }

    inline fun retry(value: Int, onBuffered: () -> Unit, onClosed: () -> Unit) {
        when (value) {
            0 -> onBuffered()
            1 -> onClosed()
            else -> send(value, onBuffered, { _ -> Unit }, onClosed, { _, _ -> Unit })
        }
    }
}

class Buffered : Channel()

fun sendThrough(channel: Channel, value: Int, log: StringBuilder): String {
    channel.send(
        value,
        { log.append("buffered;") },
        { log.append("suspend;") },
        { log.append("closed;") },
        { index, _ -> channel.retry(index - 3, { log.append("retried-buffered;") }, { log.append("retried-closed;") }) },
    )
    return log.toString()
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val direct = sendThrough(Buffered(), 0, StringBuilder())
    if (direct != "buffered;") return "FAIL direct: $direct"
    val retried = sendThrough(Buffered(), 3, StringBuilder())
    if (retried != "retried-buffered;") return "FAIL retried: $retried"
    val closed = sendThrough(Buffered(), 2, StringBuilder())
    if (closed != "closed;") return "FAIL closed: $closed"
    return "OK"
}

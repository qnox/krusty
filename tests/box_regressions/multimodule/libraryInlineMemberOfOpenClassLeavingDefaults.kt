// A library body calls an inline member of an open class and leaves a defaulted parameter out. The
// call expands the member's body and dispatches through no table slot, as a call that leaves
// nothing to a default does.

// MODULE: lib
// FILE: Library.kt
package fixture

open class Channel {
    inline fun <R> send(value: Int, onBuffered: () -> R, onClosed: () -> R, limit: Int = 3): R =
        if (value == limit) onClosed() else onBuffered()
}

class Buffered : Channel()

fun sendThrough(channel: Channel, value: Int, log: StringBuilder): String {
    channel.send(value, { log.append("buffered;") }, { log.append("closed;") })
    return log.toString()
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val direct = sendThrough(Buffered(), 0, StringBuilder())
    if (direct != "buffered;") return "FAIL direct: $direct"
    val closed = sendThrough(Buffered(), 3, StringBuilder())
    if (closed != "closed;") return "FAIL closed: $closed"
    return "OK"
}

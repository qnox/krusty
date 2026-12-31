// The superclass supplies an interface's members by delegation, and overrides without a declared
// result take the result of the `super` access they consist of.

interface Channel<E> {
    val last: E
    fun send(element: E): E
    fun count(): Int
}

class Store(override var last: Long) : Channel<Long> {
    override fun send(element: Long): Long {
        val sum = last + element
        last = sum
        return sum
    }

    override fun count() = 3
}

open class Longs(channel: Channel<Long>) : Channel<Long> by channel

open class Generic<E>(channel: Channel<E>) : Channel<E> by channel

class OverLongs(channel: Channel<Long>) : Longs(channel) {
    override fun send(element: Long) = super.send(element)
    override fun count() = super.count() + 1
    override val last get() = super.last
    fun twice(element: Long) = super.send(element) + super.send(element)
}

class OverGeneric(channel: Channel<Long>) : Generic<Long>(channel) {
    override fun send(element: Long) = super.send(element) + 1
    fun plain() = super.last
}

fun box(): String {
    val longs = OverLongs(Store(1))
    if (longs.send(2) != 3L || longs.last != 3L || longs.count() != 4) return "longs: ${longs.last}"
    if (longs.twice(1) != 9L) return "twice: ${longs.last}"
    val generic = OverGeneric(Store(5))
    if (generic.send(1) != 7L) return "generic: ${generic.last}"
    return if (generic.plain() == 6L) "OK" else "plain: ${generic.plain()}"
}

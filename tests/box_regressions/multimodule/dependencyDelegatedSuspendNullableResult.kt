// A dependency interface's suspend default with a nullable type-parameter result (`E?`), and a
// generic class that implements the interface by delegation, as kotlinx.coroutines'
// ReceiveChannel.receiveOrNull and `ChannelCoroutine<E> : Channel<E> by _channel`. A dependency
// body calls a member of the delegating class.
// MODULE: library
// FILE: Library.kt
package fixture

interface ReceiveChannel<out E> {
    fun tryReceive(): E?
    suspend fun receiveOrNull(): E? = tryReceive()
}

class Buffered<E>(private val element: E) : ReceiveChannel<E> {
    override fun tryReceive(): E? = element
}

open class ChannelCoroutine<E>(protected val _channel: ReceiveChannel<E>) : ReceiveChannel<E> by _channel

fun first(): String? = ChannelCoroutine(Buffered("OK")).tryReceive()

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String = first() ?: "fail: null"

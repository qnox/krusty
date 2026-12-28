// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the properties read here are Java bean properties of `java.net.Socket`.

import java.net.InetSocketAddress
import java.net.Socket

class State(val localAddress: InetSocketAddress?, val closed: Boolean)

class Fake(private val state: State) : Socket() {
    override fun getLocalSocketAddress() = state.localAddress

    override fun getLocalPort() = state.localAddress?.port ?: -1

    override fun isClosed() = state.closed
}

class Wrapper(val socket: Fake) : Socket() {
    override fun getLocalSocketAddress() = socket.localSocketAddress

    override fun getLocalPort() = socket.localPort

    override fun isClosed() = socket.isClosed
}

fun box(): String {
    val wrapper = Wrapper(Fake(State(null, true)))
    if (wrapper.localSocketAddress != null) return "address"
    if (wrapper.localPort != -1) return "port"
    return if (wrapper.isClosed) "OK" else "closed"
}

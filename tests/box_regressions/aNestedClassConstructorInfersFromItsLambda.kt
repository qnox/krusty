interface Send<T> {
    fun get(): T
}

sealed interface State<T> {
    class Init<T> : State<T>
    class Ready<T>(val launch: () -> Send<T>) : State<T>
}

class Out {
    class Lazy<T>(val make: () -> T)
}

class Chan<T> {
    inner class Producer(val ticket: T) : Send<T> {
        override fun get(): T = ticket
    }

    var state: State<T> = State.Init()

    fun expect(ticket: T) {
        val ready = State.Ready { Producer(ticket) }
        state = ready
    }
}

fun box(): String {
    val channel = Chan<String>()
    channel.expect("O")
    val state = channel.state
    if (state !is State.Ready) return "fail"
    val text = Out.Lazy { "K!" }
    return state.launch().get() + text.make().substring(0, 1)
}

// A class delegating an interface declares a concrete forwarder for each of its members, which a
// subclass reaches through `super`, directly or through further superclasses.
interface Named {
    val name: String
    fun greet(greeting: String): String = greeting + name
}

interface Channel<E> : Named {
    var last: String
    fun send(element: E): String
    fun close(cause: String? = null): Boolean
}

class Sink<E> : Channel<E> {
    override val name: String get() = "sink"
    override var last: String = "none"
    override fun send(element: E): String = "sent $element"
    override fun close(cause: String?): Boolean = cause == null
}

open class Delegating<E>(channel: Channel<E>) : Channel<E> by channel

open class Middle<E>(channel: Channel<E>) : Delegating<E>(channel)

class Direct(channel: Channel<String>) : Delegating<String>(channel) {
    override fun send(element: String): String = "direct " + super.send(element)
}

class Lazy<E>(channel: Channel<E>) : Middle<E>(channel) {
    override val name: String get() = "lazy " + super.name
    override var last: String
        get() = super.last
        set(value) {
            super.last = "lazy " + value
        }

    override fun send(element: E): String = "lazy " + super.send(element)
    override fun close(cause: String?): Boolean = super.close(cause)
    override fun greet(greeting: String): String = "lazy " + super.greet(greeting)
}

fun box(): String {
    val direct = Direct(Sink()).send("a")
    if (direct != "direct sent a") return direct

    val lazy = Lazy<Int>(Sink())
    lazy.last = "value"
    val result = "${lazy.send(1)}, ${lazy.name}, ${lazy.last}, ${lazy.close()}, ${lazy.greet("hi ")}"
    return if (result == "lazy sent 1, lazy sink, lazy value, true, lazy hi sink") "OK" else result
}

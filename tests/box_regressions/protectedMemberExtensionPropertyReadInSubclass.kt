// The same protected read from a SUBCLASS through its implicit dispatch receiver.

open class Base {
    protected val Int.tag: String
        get() = "OK"
}

class Child : Base() {
    fun read(): String = 0.tag
}

fun box(): String = Child().read()

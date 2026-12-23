// A program class implements a library interface with a `Unit` parameter, and the program calls
// the member through a type parameter. The `Unit` is passed as the `Unit` instance.
// MODULE: lib
interface Sink<T> {
    fun put(value: T)
}

// MODULE: main(lib)
var received = 0

object UnitSink : Sink<Unit> {
    override fun put(value: Unit) {
        received++
    }
}

class StringSink : Sink<String> {
    var last = ""
    override fun put(value: String) {
        last = value
    }
}

fun <T> feed(sink: Sink<T>, value: T) = sink.put(value)

fun box(): String {
    val strings = StringSink()
    feed(UnitSink, Unit)
    feed(strings, "ok")
    return if (received == 1 && strings.last == "ok") "OK" else "received=$received last=${strings.last}"
}

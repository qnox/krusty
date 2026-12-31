// A member of the smart-cast type that overrides the declared type's member through a generic
// supertype is not ambiguous with it: when both scopes' candidates are applicable and neither is
// more specific, the call keeps the smart-cast scope's.
interface Sink<T> {
    fun accept(value: T?): String = "sink"
}

interface StringSink : Sink<String> {
    override fun accept(value: String?): String
}

fun <T> feed(sink: Sink<in T>): String {
    if (sink is StringSink) {
        return sink.accept(null)
    }
    return "not a string sink"
}

fun box(): String {
    val result = feed<String>(
        object : StringSink {
            override fun accept(value: String?): String = "OK"
        }
    )
    return result
}

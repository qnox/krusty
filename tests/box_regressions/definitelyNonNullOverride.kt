interface Sink<T> {
    fun put(value: T & Any): String
}

class ExactSink<T> : Sink<T> {
    override fun put(value: T & Any): String = value.toString()
}

abstract class Taker {
    abstract fun <K> take(key: K & Any): String
}

class ExactTaker : Taker() {
    override fun <K> take(key: K & Any): String = key.toString()
}

fun box(): String {
    val sink: Sink<String?> = ExactSink()
    val taker: Taker = ExactTaker()
    return sink.put("O") + taker.take<String?>("K")
}

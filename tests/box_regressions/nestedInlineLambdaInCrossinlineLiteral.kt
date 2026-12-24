
fun interface Receiver<in T> {
    fun accept(value: T)
}

interface Producer<out T> {
    fun produce(receiver: Receiver<T>)
}

inline fun <T> producer(crossinline block: Receiver<T>.() -> Unit): Producer<T> =
    object : Producer<T> {
        override fun produce(receiver: Receiver<T>) {
            receiver.block()
        }
    }

inline fun <T, R> Producer<T>.convert(
    crossinline transform: Receiver<R>.(T) -> Unit
): Producer<R> = producer {
    produce { value -> transform(value) }
}

fun box(): String {
    val source = producer<String> { accept("OK") }
    var result = "FAIL"
    source.convert<String, String> { accept(it) }.produce { result = it }
    return result
}

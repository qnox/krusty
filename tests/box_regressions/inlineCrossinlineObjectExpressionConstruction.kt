interface Collector<in T> {
    fun emit(value: T)
}

interface Source<out T> {
    fun collect(collector: Collector<T>)
}

fun <T> sourceOf(value: T): Source<T> = object : Source<T> {
    override fun collect(collector: Collector<T>) {
        collector.emit(value)
    }
}

inline fun <T, R> Source<T>.transform(
    crossinline step: Collector<R>.(value: T) -> Unit
): Source<R> = object : Source<R> {
    override fun collect(collector: Collector<R>) {
        this@transform.collect(object : Collector<T> {
            override fun emit(value: T) {
                collector.step(value)
            }
        })
    }
}

inline fun <T, R> Source<T>.mapped(crossinline step: (value: T) -> R): Source<R> =
    transform { value -> emit(step(value)) }

fun joined(source: Source<List<String>>): Source<String> = source.mapped { it.joinToString(":") }

fun box(): String {
    var captured = ""
    joined(sourceOf(listOf("a", "b"))).collect(object : Collector<String> {
        override fun emit(value: String) {
            captured = value
        }
    })
    return if (captured == "a:b") "OK" else captured
}

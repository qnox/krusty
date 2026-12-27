// The value arguments of an extension call fix a type parameter that a lambda takes as input,
// before that lambda is analyzed.

class Source<out T>(val value: T)

class Sink<in T>(val prefix: String)

fun <R, T> Sink<R>.drain(
    sources: Array<out Source<T>>,
    factory: () -> Array<T?>,
    consume: Sink<R>.(Array<T>) -> Unit,
) {
    val array = factory()
    for (index in sources.indices) array[index] = sources[index].value
    @Suppress("UNCHECKED_CAST")
    consume(array as Array<T>)
}

inline fun <reified T> join(sink: Sink<String>, vararg sources: Source<T>): String {
    var joined = sink.prefix
    sink.drain(sources, { arrayOfNulls(2) }, { values ->
        for (value in values) joined += value
    })
    return joined
}

fun box(): String = join(Sink<String>(""), Source("O"), Source("K"))

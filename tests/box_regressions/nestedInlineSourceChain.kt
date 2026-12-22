interface Collector<in T> { fun emit(value: T) }
interface Source<out T> { fun collect(collector: Collector<T>) }
inline fun <T, R> Source<T>.transform(crossinline step: Collector<R>.(T) -> Unit): Source<R> = object : Source<R> {
    override fun collect(collector: Collector<R>) {
        this@transform.collect(object : Collector<T> {
            override fun emit(value: T) { collector.step(value) }
        })
    }
}
inline fun <T, R> Source<T>.mapped(crossinline step: (T) -> R): Source<R> = transform { value -> emit(step(value)) }
fun joined(source: Source<List<String>>): Source<String> = source.mapped { it.joinToString(":") }
fun box(): String {
    val src = object : Source<List<String>> { override fun collect(collector: Collector<List<String>>) { collector.emit(listOf("a", "b")) } }
    var r = ""
    joined(src).collect(object : Collector<String> { override fun emit(value: String) { r = value } })
    return if (r == "a:b") "OK" else r
}

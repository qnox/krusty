interface Source<out T> { fun get(): T }
class TextSource(private val text: String) : Source<String> { override fun get() = text }
interface Sink<in T> { fun put(value: T) }
class TextSink : Sink<CharSequence> {
    var value = ""
    override fun put(value: CharSequence) { this.value = value.toString() }
}

fun <T> widen(source: Source<T>): Source<CharSequence>
    where T : Comparable<T>, T : CharSequence = source
fun <T> narrow(sink: Sink<CharSequence>): Sink<T>
    where T : Comparable<T>, T : CharSequence = sink
fun <T> keepOrThrow(value: T, fail: Boolean): T
    where T : Comparable<T>, T : CharSequence = if (fail) error("stop") else value

fun box(): String {
    val source = widen(TextSource("O"))
    val sink = TextSink()
    narrow<String>(sink).put(keepOrThrow("K", false))
    return source.get().toString() + sink.value
}

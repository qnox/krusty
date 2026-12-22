// A crossinlined anonymous object built inside another inline function's body is regenerated for
// each call, and every construction in the copied body selects the constructor of the copy it
// builds: the object's captured lambda keeps its declared type, not the one a caller substituted.
class Block(val block: () -> Int)

interface Sink<in T> {
    fun put(value: T)
}

interface Source<out T> {
    fun drain(sink: Sink<T>)
}

inline fun <T> source(crossinline body: Sink<T>.() -> Unit): Source<T> = object : Source<T> {
    override fun drain(sink: Sink<T>) {
        sink.body()
    }
}

inline fun <T, R : Any> Source<T>.mapNotNull(crossinline transform: (T) -> R?): Source<R> {
    val upstream = this
    return source {
        val out = this
        upstream.drain(object : Sink<T> {
            override fun put(value: T) {
                val transformed = transform(value) ?: return
                out.put(transformed)
            }
        })
    }
}

fun <T> sourceOf(value: T): Source<T> = source { put(value) }

fun <T> Source<T>.toList(): List<T> {
    val result = mutableListOf<T>()
    drain(object : Sink<T> {
        override fun put(value: T) {
            result.add(value)
        }
    })
    return result
}

fun blocks(flag: Boolean): Source<Block> = sourceOf(flag).mapNotNull { if (it) Block({ 333 }) else null }

fun box(): String {
    val kept = blocks(true).toList()
    val dropped = blocks(false).toList()
    if (kept.size != 1) return "FAIL: kept ${kept.size}"
    if (kept.single().block() != 333) return "FAIL: block ${kept.single().block()}"
    if (dropped.size != 0) return "FAIL: dropped ${dropped.size}"
    return "OK"
}

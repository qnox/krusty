// A `when` branch keeps the declared type beside what its condition proved, as an `if` branch does.

interface Flow<out T> { fun get(): T }
interface Marker<out T> : Flow<T>
class Marked<T>(val v: T) : Marker<T> { override fun get(): T = v }

fun <T> Flow<T>.viaWhen(): Flow<T> = when (this) {
    is Marker<*> -> this
    else -> Marked(get())
}

fun <T> Flow<T>.viaIf(): Flow<T> {
    if (this is Marker<*>) return this
    return Marked(get())
}

fun <T> Flow<T>.named(x: Flow<T>): Flow<T> = when (x) {
    is Marker<*> -> x
    else -> x
}

fun box(): String {
    val o: Flow<String> = Marked("O")
    val k: Flow<String> = Marked("K")
    return o.viaWhen().get() + o.named(k).viaIf().get()
}

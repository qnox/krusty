// WITH_STDLIB
interface Sink<T> {
    fun accept(value: T)
}

var seen = 0

inline fun <T : Any> sinkOf(crossinline action: (T) -> Unit): Sink<T> =
    object : Sink<T> {
        override fun accept(value: T) = action(value)
    }

fun box(): String {
    sinkOf<Int> { seen = it + 1 }.accept(41)
    return if (seen == 42) "OK" else "FAIL: $seen"
}

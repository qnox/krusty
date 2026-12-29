fun interface Numbered<T : Number> {
    fun get(): T
}

typealias Numbers<E> = Numbered<E>

fun box(): String = try {
    Numbers { "text" }
    "accepted"
} catch (e: Throwable) {
    "failed to link"
}

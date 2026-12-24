// WITH_STDLIB

class Failing<T> : Iterator<T> {
    override fun hasNext(): Boolean = TODO()
    override fun next(): T = TODO()
}

class Empty<T> : Collection<T> {
    override val size: Int get() = 0
    override fun isEmpty() = true
    override fun iterator(): Iterator<T> = Failing()
    override fun containsAll(elements: Collection<T>) = elements.isEmpty()
    override fun contains(element: T) = false
}

fun box(): String {
    val empty: Collection<String> = Empty()
    if (!empty.isEmpty() || empty.size != 0 || empty.contains("a")) return "Fail 1"
    try {
        empty.iterator().hasNext()
        return "Fail 2"
    } catch (e: NotImplementedError) {
    }
    return "OK"
}

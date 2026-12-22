// A library class whose superclass is an inner class of a generic outer class delegates to that
// superclass's constructor, passing the outer class's type arguments from its declared supertype,
// on every lane (on Native and Wasm the bodies are lowered from the library's KLIB). The standard
// library's `AbstractList.listIterator` is such a class: its list iterator extends the list's
// private inner iterator.
// MODULE: lib
open class Source<T>(private val items: List<T>) {
    open inner class Cursor<R>(private val start: Int, val tag: R) {
        fun peek(): T = items[start]
    }
}

class Letters(items: List<String>) : Source<String>(items) {
    inner class Walker(start: Int, private val step: Int) : Cursor<Int>(start, step) {
        fun second(): String = peek() + tag
    }

    fun walk(start: Int, step: Int): Walker = Walker(start, step)
}

class Triple3<T>(private val first: T, private val second: T, private val third: T) : AbstractList<T>() {
    override val size: Int get() = 3
    override fun get(index: Int): T = when (index) {
        0 -> first
        1 -> second
        else -> third
    }
}

fun describeWalker(): String = Letters(listOf("a", "b", "c")).walk(2, 1).second()

fun describeListIterator(): String {
    val iterator = Triple3("x", "y", "z").listIterator(1)
    return iterator.next() + iterator.previous() + iterator.previous()
}

// MODULE: main(lib)
fun box(): String {
    val described = describeWalker() + " " + describeListIterator()
    return if (described == "c1 yyx") "OK" else described
}

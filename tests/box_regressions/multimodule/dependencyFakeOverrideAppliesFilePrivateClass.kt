// MODULE: library
// FILE: Library.kt
package fixture

abstract class Registry<S : Any> {
    private val freed = ArrayList<S>()

    protected open fun free(slot: S) {
        freed.add(slot)
    }

    protected fun freedCount(): Int = freed.size

    abstract fun create(): S
}

// A class private to its file is the argument its subclass applies to the generic superclass, so
// the calls of the members it inherits are fake overrides whose parameter is that private class.
private class Slot(val index: Int)

private class Pool : Registry<Slot>() {
    private var next = 0

    override fun create(): Slot = Slot(next++)

    fun cycle(): String {
        val first = create()
        val second = create()
        free(first)
        free(second)
        return "${first.index}${second.index}:${freedCount()}"
    }
}

fun cycle(): String = Pool().cycle()

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val result = cycle()
    return if (result == "01:2") "OK" else result
}

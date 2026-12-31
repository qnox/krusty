// A `super` access into a class of another file that delegates a collection of unsigned numbers
// enters the member that class has for the collection's.

// FILE: parents.kt
open class Unsigned(numbers: MutableList<UInt>) : MutableCollection<UInt> by numbers

// FILE: main.kt
class Shifted(numbers: MutableList<UInt>) : Unsigned(numbers) {
    override val size: Int get() = super.size + 10
    override fun remove(element: UInt): Boolean = super.remove(element + 1u)
    override fun contains(element: UInt): Boolean = super.contains(element + 1u)
}

fun answers(): String {
    val shifted: MutableCollection<UInt> = Shifted(mutableListOf(1u, 2u, 3u))
    return "${shifted.size} ${shifted.remove(1u)} ${shifted.contains(1u)} ${shifted.size}"
}

fun box(): String {
    val answers = answers()
    return if (answers == "13 true false 12") "OK" else answers
}

// A class that delegates a collection has a member of its own for each of the collection's. A
// `super` access from a class extending it enters that member, never one that dispatches back to
// the override, and an ordinary call reaches what the instance's own class makes of it.

// FILE: parents.kt
open class Numbers(numbers: MutableList<Int>) : MutableList<Int> by numbers

open class Named(names: MutableMap<String, Int>) : MutableMap<String, Int> by names

open class Text(text: CharSequence) : CharSequence by text

// FILE: main.kt
class Doubled(numbers: MutableList<Int>) : Numbers(numbers) {
    override val size: Int get() = super.size * 2
    override fun get(index: Int): Int = super.get(index) * 2
    override fun remove(element: Int): Boolean = !super.remove(element)
    override fun removeAt(index: Int): Int = super.removeAt(index) * 2
    override fun contains(element: Int): Boolean = !super.contains(element)
    override fun indexOf(element: Int): Int = super.indexOf(element) - 5
    override fun add(element: Int): Boolean = super.add(element + 1)
}

class Counted(names: MutableMap<String, Int>) : Named(names) {
    override val size: Int get() = super.size + 100
    override val keys: MutableSet<String> get() = super.keys.map { "<$it>" }.toMutableSet()
    override fun get(key: String): Int? = super.get(key)?.plus(1)
    override fun remove(key: String): Int? = super.remove(key)?.times(2)
}

open class Measured(text: CharSequence) : Text(text) {
    fun own(): Int = super.length

    inner class Within {
        fun outer(): String = "${super@Measured.length}${super@Measured.get(1)}"
    }
}

class Longer(text: CharSequence) : Measured(text) {
    override val length: Int get() = super.length * 10
    override fun get(index: Int): Char = super.get(index) + 1
}

open class Pair2(first: MutableList<String>) : MutableList<String> by first

class Loud(first: MutableList<String>) : Pair2(first) {
    override fun removeAt(index: Int): String = super.removeAt(index) + "!"
    override fun remove(element: String): Boolean = super.remove(element + "!")
    override val size: Int get() = -super.size
}

fun numbers(): String {
    val plain = Numbers(mutableListOf(4, 5, 6))
    val removed = plain.removeAt(0) + plain.removeAt(1)
    val doubled: Numbers = Doubled(mutableListOf(1, 3))
    doubled.add(6)
    val erased: MutableList<Int> = doubled
    return "$removed ${plain.size} ${plain.remove(5)} ${plain.size} | ${doubled.size} " +
        "${doubled[0]} ${doubled.remove(7)} ${doubled.contains(3)} ${doubled.indexOf(3)} | " +
        "${erased.size} ${erased[1]} ${erased.removeAt(0)} ${erased.contains(9)} ${erased.size}"
}

fun named(): String {
    val counted: Named = Counted(mutableMapOf("a" to 1, "b" to 2))
    return "${counted.size} ${counted.keys} ${counted["a"]} ${counted.remove("b")} ${counted.size}"
}

fun text(): String {
    val longer: Measured = Longer("abc")
    val erased: CharSequence = longer
    return "${longer.length} ${longer.own()} ${longer.Within().outer()} ${erased.length} ${erased[0]}"
}

fun strings(): String {
    val loud: MutableList<String> = Loud(mutableListOf("a", "b!", "c"))
    return "${loud.removeAt(0)} ${loud.remove("b")} ${loud.size}"
}

fun box(): String {
    if (numbers() != "10 1 true 0 | 6 2 false false -4 | 4 6 2 true 2") return numbers()
    if (named() != "102 [<a>, <b>] 2 4 101") return named()
    if (text() != "30 3 3b 30 b") return text()
    if (strings() != "a! true -1") return strings()
    return "OK"
}

// `removeAt` overridden over a parent that has the member by delegation: the override runs through
// every type the list is used at, whichever the result's representation is.

open class Numbers(numbers: MutableList<Int>) : MutableList<Int> by numbers

open class Doubled(numbers: MutableList<Int>) : Numbers(numbers) {
    override fun removeAt(index: Int): Int = index * 2
}

class Tripled(numbers: MutableList<Int>) : Doubled(numbers) {
    override fun removeAt(index: Int): Int = index * 3
}

open class Names(names: MutableList<String>) : MutableList<String> by names

class Loud(names: MutableList<String>) : Names(names) {
    override fun removeAt(index: Int): String = "loud$index"
}

fun <T> removed(items: MutableList<T>): T = items.removeAt(2)

fun box(): String {
    val numbers = mutableListOf(7, 8, 9)
    val doubled: Numbers = Doubled(numbers)
    if (removed(doubled) != 4 || doubled.removeAt(1) != 2) return "doubled"
    val tripled: Doubled = Tripled(numbers)
    if (removed(tripled) != 6 || tripled.removeAt(1) != 3) return "tripled"
    val loud: Names = Loud(mutableListOf("a", "b", "c"))
    if (removed(loud) != "loud2" || loud.removeAt(1) != "loud1") return "loud"
    if (removed(Numbers(numbers)) != 9 || numbers.size != 2) return "parent"
    return "OK"
}

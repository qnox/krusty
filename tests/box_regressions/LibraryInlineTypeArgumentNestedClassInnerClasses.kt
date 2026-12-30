// A nested class named only as a type argument of a library inline call (`let`, `also`, `run`) keeps
// its `InnerClasses` row in the caller, as the reference compiler's inliner maps the argument.
private object Holder {
    fun make(count: Int): List<Item> = List(count) { Item(it) }

    fun total(items: List<Item>): Int = items.sumOf { it.value }

    fun other(count: Int): List<Other> = List(count) { Other(it + 1) }

    data class Item(val value: Int)

    data class Other(val value: Int)
}

class Caller {
    fun viaLet(count: Int): Int = Holder.make(count).let { Holder.total(it) }

    fun viaRun(count: Int): Int = Holder.other(count).run { sumOf { it.value } }

    fun viaAlso(count: Int): Int {
        var seen = 0
        Holder.make(count).also { seen = it.size }
        return seen
    }
}

fun box(): String {
    val caller = Caller()
    val total = caller.viaLet(4) + caller.viaRun(3) + caller.viaAlso(2)
    return if (total == 6 + 6 + 2) "OK" else "total: $total"
}

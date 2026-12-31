// A `super` access enters the parent's own member, also where the parent is declared in another
// file: a function or property it declares, inherits or delegates, open or final, whether or not
// the two carry the value alike.

// FILE: contract.kt
interface Cell<T> {
    var value: T
    val label: Any
    fun next(): T
    fun put(value: T): Any
}

class Stored(override var value: Int) : Cell<Int> {
    override val label: Any get() = "stored"
    override fun next(): Int = value + 1
    override fun put(value: Int): Any {
        this.value = value
        return "put$value"
    }
}

// FILE: parent.kt
open class Delegating(cell: Cell<Int>) : Cell<Int> by cell

open class Inheriting(cell: Cell<Int>) : Delegating(cell)

abstract class Declaring<T>(first: T) {
    open var plain: T = first
    open val computed: Any get() = "computed $plain"
    open val lazily: Long by lazy { 40L }
    var final: Int = 1
    open fun answer(value: T): T = value
    fun closed(by: Int): Int = final + by
    override fun toString(): String = "declaring"
}

open class Between(first: Int) : Declaring<Int>(first) {
    override fun answer(value: Int): Int = value + 100
}

// FILE: main.kt
class Entering(cell: Cell<Int>) : Inheriting(cell) {
    override var value: Int
        get() = super.value * 10
        set(value) {
            super.value = value + 1
        }
    override val label: String get() = "entering ${super.label}"
    override fun next(): Int = super.next() * 2
    override fun put(value: Int): String = "${super.put(value)}!"
}

class Leaf : Between(3) {
    override var plain: Int
        get() = super.plain + 1
        set(value) {
            super.plain = value * 2
        }
    override val computed: String get() = "${super.computed}?"
    override val lazily: Long get() = super.lazily + 2
    override fun answer(value: Int): Int = super.answer(value) + 1
    fun finals(): Int {
        super.final = super.final + 4
        return super.final * 100 + super.closed(2)
    }
    override fun toString(): String = "leaf " + super.toString()
}

fun <T> visit(cell: Cell<T>, value: T): String {
    val before = "${cell.value} ${cell.label} ${cell.next()} ${cell.put(value)}"
    cell.value = value
    return "$before ${cell.value}"
}

fun box(): String {
    val visited = visit(Entering(Stored(5)), 7)
    if (visited != "50 entering stored 12 put7! 80") return visited
    val leaf = Leaf()
    val read = "${leaf.plain} ${leaf.computed} ${leaf.lazily} ${leaf.answer(1)} ${leaf.finals()} $leaf"
    if (read != "4 computed 4? 42 102 507 leaf declaring") return read
    val declaring: Declaring<Int> = leaf
    declaring.plain = 6
    return if (declaring.plain == 13) "OK" else "${declaring.plain}"
}

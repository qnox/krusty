// WITH_STDLIB
// A dependency body that assigns through an inline property accessor of another dependency
// class: the setter's value parameter and the getter's context are both expanded in the body.
// MODULE: lib
// FILE: Library.kt
package fixture

class Cell {
    @PublishedApi
    internal var stored = 0

    inline var value: Int
        get() = stored
        set(next) {
            stored = next
        }
}

class Counter {
    private val cell = Cell()

    fun add(amount: Int): Int {
        cell.value = cell.value + amount
        return cell.value
    }
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val counter = Counter()
    counter.add(2)
    val total = counter.add(3)
    return if (total == 5) "OK" else "fail: $total"
}

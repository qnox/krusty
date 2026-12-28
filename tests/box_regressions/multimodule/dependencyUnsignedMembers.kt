// MODULE: lib
// FILE: Lib.kt
package fixture.unsignedmembers

class Storage<E> {
    private var capacity = 64
    private var size = 0
    private var growthLimit = 0

    fun add(element: E): Boolean {
        size++
        adjustStorage()
        return element != null
    }

    private fun adjustStorage() {
        growthLimit = if (capacity > 8 && size.toULong() * 32UL <= capacity.toULong() * 25UL) capacity - size else -1
    }

    fun limit(): Int = growthLimit
}

fun order(a: ULong, b: ULong): Int = a.compareTo(b)

fun product(a: ULong, b: ULong): ULong = a * b

fun quotient(a: ULong, b: ULong): ULong = a / b + a % b

// MODULE: main(lib)
// FILE: Main.kt
package fixture.unsignedmembers

fun box(): String {
    val storage = Storage<String>()
    if (!storage.add("a") || storage.limit() != 63) return "storage"
    if (order(3uL, 5uL) >= 0 || order(18446744073709551615uL, 1uL) <= 0 || order(4uL, 4uL) != 0) return "order"
    if (product(6uL, 7uL) != 42uL) return "product"
    if (quotient(17uL, 5uL) != 5uL) return "quotient"
    return "OK"
}

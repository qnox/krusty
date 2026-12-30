// A library class reads its own nullable `private val` after testing it against `null`, as
// kotlinx serialization's `StreamingJsonEncoder` initializer does with its `modeReuseCache`.
// kotlinc serializes the smart cast of a stable property as the bare getter call, with no
// `IMPLICIT_CAST`.
// MODULE: lib
package fixture

class Cache(private val slots: Array<Cache?>?, private val index: Int) {
    init {
        if (slots != null) {
            if (slots[index] !== null || slots[index] !== this) slots[index] = this
        }
    }

    fun owns(): Boolean = slots != null && slots[index] === this
}

// MODULE: main(lib)
package fixture

fun box(): String {
    val slots = arrayOfNulls<Cache>(2)
    val cache = Cache(slots, 1)
    if (slots[1] !== cache) return "store"
    if (!cache.owns()) return "owns"
    if (Cache(null, 0).owns()) return "absent"
    return "OK"
}

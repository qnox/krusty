// Membership in the `indices` of a collection, an array, a string or an unsigned array compares
// the value with 0 and with the receiver's size, as kotlinc's `IndicesHandler` reads it, in a
// library's inline body expanded in another module as in a body of its own. The receiver and the
// value are evaluated once, the receiver first, and a value of a narrower or wider numeric
// type is compared in the widest of its type and `Int`.
// MODULE: lib
inline fun <T> Collection<T>.hasIndex(index: Int): Boolean = index in indices

inline fun <T> Array<T>.lacksIndex(index: Int): Boolean = index !in indices

inline fun CharSequence.hasCharAt(index: Long): Boolean = index in indices

@OptIn(ExperimentalUnsignedTypes::class)
inline fun UIntArray.hasSlot(index: Byte): Boolean = index in indices

fun IntArray.hasCell(index: Int): Boolean = index in indices

// MODULE: main(lib)
@OptIn(ExperimentalUnsignedTypes::class)
fun box(): String {
    var order = ""
    fun <T> seen(label: String, value: T): T {
        order += label
        return value
    }
    val results = listOf(
        seen("L", listOf("a", "b", "c")).hasIndex(seen("i", 2)),
        seen("L", listOf("a")).hasIndex(seen("i", 1)),
        seen("S", setOf(1, 2)).hasIndex(seen("i", -1)),
        seen("A", arrayOf(1, 2)).lacksIndex(seen("i", 2)),
        seen("A", arrayOf(1, 2)).lacksIndex(seen("i", 0)),
        seen("T", "kotlin").hasCharAt(seen("i", 5L)),
        seen("T", StringBuilder("ab")).hasCharAt(seen("i", 2L)),
        seen("U", uintArrayOf(1u, 2u, 3u)).hasSlot(seen("i", 2.toByte())),
        seen("U", UIntArray(0)).hasSlot(seen("i", 0.toByte())),
        seen("I", intArrayOf(7)).hasCell(seen("i", 0)),
        seen("i", 3) in seen("L", listOf(1, 2, 3)).indices,
        seen("i", 0) !in seen("T", "").indices,
    )
    val expected = listOf(true, false, false, true, false, true, false, true, false, true, false, true)
    if (results != expected) return "results $results"
    if (order != "LiLiSiAiAiTiTiUiUiIiLiTi") return "order $order"
    return "OK"
}

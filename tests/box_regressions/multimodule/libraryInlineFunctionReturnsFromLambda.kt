// A library inline function returns from itself inside the lambda it passes to another inline
// function, which loops until that lambda returns. Each call of the outer function leaves its
// own expansion at that `return`, never the caller around it.

// MODULE: lib
// FILE: Library.kt
package fixture

class Holder {
    private var state: Any? = "abc"
    var promotions = 0

    private inline fun loopOnState(block: (Any?) -> Unit): Nothing {
        while (true) {
            block(state)
        }
    }

    private fun promote(current: String) {
        promotions++
        state = current.length
    }

    private inline fun tryPut(value: Int, tryAdd: (Int, Int) -> Boolean): Boolean {
        loopOnState { current ->
            when (current) {
                is String -> promote(current)
                is Int -> if (tryAdd(current, value)) return true else state = null
                else -> return false
            }
        }
    }

    fun put(value: Int): Boolean = tryPut(value) { size, added -> size + added > 4 }

    fun putBoth(first: Int, second: Int): String {
        val a = tryPut(first) { size, added -> size < added }
        state = "xy"
        val b = put(second)
        return "$a,$b"
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    val holder = Holder()
    if (!holder.put(2)) return "Fail put"
    if (holder.promotions != 1) return "Fail promotions: ${holder.promotions}"
    if (holder.put(1)) return "Fail put again"
    val other = Holder()
    val both = other.putBoth(5, 3)
    if (both != "true,true") return "Fail both: $both"
    if (other.promotions != 2) return "Fail other promotions: ${other.promotions}"
    return "OK"
}

// MODULE: lib
// FILE: Lib.kt
package fixture.capturedreceiver

inline fun <T> List<T>.eachOf(action: (T) -> Unit) {
    for (index in 0 until size) action(this[index])
}

inline fun <R> locked(block: () -> R): R = block()

class Recorder {
    private val seen = ArrayList<Int>()

    fun record(): Int {
        var values = emptyList<Int>()
        val total = locked {
            values = listOf(1, 2, 3)
            values.size
        }
        var complete = false
        try {
            run {
                values.eachOf { seen.add(it * total) }
            }
            complete = true
        } finally {
            if (!complete) seen.clear()
        }
        return seen.sum()
    }
}

// MODULE: main(lib)
// FILE: Main.kt
package fixture.capturedreceiver

fun box(): String {
    val sum = Recorder().record()
    return if (sum == 18) "OK" else "fail: $sum"
}

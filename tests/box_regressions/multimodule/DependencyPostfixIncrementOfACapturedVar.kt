// A library inline member loops while a lambda condition post-increments a variable it
// captures, and a lambda returns the old value of a captured counter. The compiler's temporary
// holds the value read before the increment, not the incremented one.
// MODULE: lib
class Counter {
    var total = 0

    private inline fun repeatWhile(crossinline condition: () -> Boolean) {
        while (condition()) {
            total += 10
        }
    }

    fun loop(limit: Int) {
        var index = 0
        repeatWhile { index++ < limit }
    }

    fun oldValue(start: Int): Int {
        var counter = start
        val next = { counter++ }
        val old = next()
        return old * 100 + counter
    }
}

// MODULE: main(lib)
fun box(): String {
    val counter = Counter()
    counter.loop(3)
    if (counter.total != 30) return "fail: loop ${counter.total}"
    val old = counter.oldValue(5)
    if (old != 506) return "fail: old value $old"
    return "OK"
}

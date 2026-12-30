// A reference `vararg` is an `Array<out E>` to its callers, so a constructor takes a spread or named
// whole array of a subtype of the element, as a function does (mirai's `ExceptionCollector`, which
// spreads an `Array<Throwable>` into `vararg initials: Throwable?`).

class Collector {
    val count: Int
    val last: String?

    constructor() {
        count = 0
        last = null
    }

    constructor(initial: String?) {
        count = 1
        last = initial
    }

    constructor(vararg initials: String?) {
        count = initials.size
        last = initials[initials.size - 1]
    }
}

class Items<T>(vararg val items: T)

fun collect(words: Array<String>): Collector = Collector(*words)

fun box(): String {
    val words = arrayOf("x", "O")
    val spread = collect(words)
    if (spread.count != 2) return "fail: ${spread.count}"
    val named = Collector(initials = arrayOf("x", "y", "K"))
    if (named.count != 3) return "fail: ${named.count}"
    val numbers: Array<Int> = arrayOf(1, 2)
    val items = Items<Number>(*numbers)
    if (items.items.size != 2) return "fail: ${items.items.size}"
    return spread.last + named.last
}

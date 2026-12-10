// A lambda passed to an inline member extension runs in its caller's frame, so a `return` in it
// leaves the enclosing function, from the class's own member and from its companion.
class Counter {
    fun firstOver(limit: Long): Int {
        return 1L.visit { size ->
            if (size >= limit) return 1
            return 0
        }
    }

    fun nested(limit: Long): Int {
        3L.visit { current ->
            current.within { size ->
                if (size >= limit) return 10
                return 20
            }
        }
        return -1
    }

    inline fun <T> Long.visit(block: (Long) -> T): T = block(this)

    companion object {
        inline fun <T> Long.within(block: (Long) -> T): T = block(this)
    }
}

fun box(): String {
    val counter = Counter()
    if (counter.firstOver(1) != 1) return "fail: member extension, taken"
    if (counter.firstOver(5) != 0) return "fail: member extension, fallen through"
    if (counter.nested(2) != 10) return "fail: companion extension, taken"
    if (counter.nested(9) != 20) return "fail: companion extension, fallen through"
    return "OK"
}

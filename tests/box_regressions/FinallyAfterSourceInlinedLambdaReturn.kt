// A non-local `return` from a lambda passed to an inline function declared in the same class, inside
// `try { } finally { }`: the locals of the expanded bodies end at the returned value's spill and
// resume after the return, as kotlinc's inliner splits them around the finally copy.
class Lock {
    var released = 0
    var state = 0

    inline fun loop(action: (Int) -> Unit): Nothing {
        while (true) action(state)
    }

    fun <T> withLock(result: T): T {
        try {
            loop { current ->
                check(current == 0)
                if (!advance()) return@loop
                return result
            }
        } finally {
            released++
        }
    }

    fun advance(): Boolean {
        state = 1
        return true
    }
}

fun box(): String {
    val lock = Lock()
    if (lock.withLock("done") != "done") return "FAIL result"
    if (lock.released != 1) return "FAIL released ${lock.released}"
    return "OK"
}

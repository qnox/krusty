// A non-local `return` from an inline lambda inside `try { } finally { }`: the inlined return
// becomes the store of the returned value, so the lambda's locals end there and the instructions
// that run the finally block and return carry no line of their own.
class Lock {
    var released = 0

    fun <T> immediate(result: T): T {
        try {
            run { return result }
        } finally {
            released++
        }
    }

    fun <T> conditional(result: T, leave: Boolean): T {
        try {
            run {
                if (leave) return result
                released += 10
            }
        } finally {
            released++
        }
        return result
    }

    fun <T> inLoop(result: T): T {
        try {
            while (true) {
                run { return result }
            }
        } finally {
            released++
        }
    }
}

fun box(): String {
    val lock = Lock()
    if (lock.immediate("a") != "a") return "FAIL immediate"
    if (lock.conditional("b", true) != "b") return "FAIL conditional leave"
    if (lock.conditional("c", false) != "c") return "FAIL conditional stay"
    if (lock.inLoop("d") != "d") return "FAIL inLoop"
    if (lock.released != 14) return "FAIL released ${lock.released}"
    return "OK"
}

// A non-local `return` from an inline lambda inside `try { } finally { }`: the inlined return
// becomes the store of the returned value, so the lambda's locals end there and the instructions
// that run the finally block and return carry no line of their own. The finally copy is numbered on
// its own, so the code after it is numbered as if it were not there.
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

var log = ""

fun inForEach(l: List<Int>): Int { try { l.forEach { if (it > 1) return it }; return 0 } finally { log += "f" } }
fun inForEachOfStrings(l: List<String>): String { try { l.forEach { if (it.isEmpty()) return it }; return "?" } finally { log += "f" } }
fun inCountedLoop(x: Int): Int { for (k in 0..x) { try { run { if (k == 2) return k } } finally { log += k } }; return 0 }
fun atLambdaEnd(x: Int): Int { try { run { if (x == 2) return x } } finally { println(x) }; return 0 }
fun throughTwo(x: Int): Int { try { try { run { if (x > 1) return x } } finally { println("in") } } finally { println("out") }; return 1 }
fun severalLines(x: Int): Int {
    try {
        run {
            if (x == 2) return x
        }
    } finally {
        println(x)
    }
    return 0
}
fun nothing(x: Int) {
    try { run { if (x == 2) return } } finally { println(x) }
    log += "after"
}

fun box(): String {
    val lock = Lock()
    if (lock.immediate("a") != "a") return "FAIL immediate"
    if (lock.conditional("b", true) != "b") return "FAIL conditional leave"
    if (lock.conditional("c", false) != "c") return "FAIL conditional stay"
    if (lock.inLoop("d") != "d") return "FAIL inLoop"
    if (lock.released != 14) return "FAIL released ${lock.released}"
    if (inForEach(listOf(1, 2)) != 2) return "FAIL inForEach"
    if (inForEachOfStrings(listOf("a", "")) != "") return "FAIL inForEachOfStrings"
    if (inCountedLoop(3) != 2) return "FAIL inCountedLoop"
    if (atLambdaEnd(2) != 2 || atLambdaEnd(1) != 0) return "FAIL atLambdaEnd"
    if (throughTwo(2) != 2 || throughTwo(0) != 1) return "FAIL throughTwo"
    if (severalLines(2) != 2 || severalLines(1) != 0) return "FAIL severalLines"
    nothing(2)
    nothing(1)
    if (log != "ff012after") return "FAIL log $log"
    return "OK"
}

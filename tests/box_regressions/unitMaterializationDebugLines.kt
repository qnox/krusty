// WITH_STDLIB

private var trace = ""
private fun log(tag: String) {
    trace += tag
}

inline fun <T> myRun(block: () -> T): T = block()
inline fun <T> inlineId(x: T): T = x

fun unitA() { log("a") }
fun unitB() { log("b") }
fun consume(u: Any?) { log(u.toString().take(1)) }

val topMultiline = run {
    log("1")
}
val topOneline = run { log("2") }
val topMyRun = myRun {
    log("3")
}
val topInlineId = inlineId(Unit)

class Holder {
    val prop = run {
        log("4")
    }
    var assigned: Any = Unit

    fun assignCases() {
        assigned = run {
            log("5")
        }
        var localVar: Unit = Unit
        localVar = run {
            log("6")
        }
        if (localVar != Unit) throw AssertionError()
    }
}

fun callArgs() {
    consume(run {
        log("7")
    })
    consume(myRun {
        log("8")
    })
}

fun localVals(cond: Boolean) {
    val a = run {
        log("9")
    }
    val b: Any = run {
        log("A")
    }
    val c = inlineId(Unit)
    val d: Any = inlineId(Unit)
    val e = if (cond) unitA() else unitB()
    val f: Any = if (!cond) unitA() else unitB()
    val fn: () -> Unit = {
        log("C")
        42
    }
    fn()
    if (a != Unit || b != Unit || c != Unit || d != Unit || e != Unit || f != Unit) {
        throw AssertionError()
    }
}

fun box(): String {
    val h = Holder()
    h.assignCases()
    callArgs()
    localVals(true)
    val expected = "1234567k8k9AabC"
    return if (trace == expected) "OK" else "fail: $trace"
}

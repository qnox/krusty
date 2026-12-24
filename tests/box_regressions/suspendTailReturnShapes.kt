import kotlin.coroutines.*

var log = ""

class Holder {
    fun touch() {
        log += "t;"
    }
}

fun touchTop() {
    log += "f;"
}

suspend fun await(x: Int) {
    log += "a$x;"
}

suspend fun awaitInt(x: Int): Int {
    log += "i$x;"
    return x * 10
}

fun cond(v: Boolean) = v

suspend fun unitIfBraced(v: Boolean) {
    if (cond(v)) {
        await(1)
    }
}

suspend fun unitIfUnbraced(v: Boolean) {
    if (cond(v))
        await(2)
}

suspend fun unitIfExplicitTrailingUnit(v: Boolean) {
    if (cond(v)) {
        await(3)
        Unit
    }
}

suspend fun unitIfElse(v: Boolean) {
    if (cond(v)) {
        await(4)
    } else {
        await(5)
    }
}

suspend fun exprUnitIf(v: Boolean) =
    if (cond(v)) {
        await(6)
    } else {
        Unit
    }

suspend fun exprUnitIfElse(v: Boolean) =
    if (cond(v))
        await(7)
    else
        await(8)

suspend fun exprIntIf(v: Boolean): Int =
    if (cond(v)) {
        awaitInt(9)
    } else {
        2
    }

suspend fun elvisSafeCallUnit(x: Holder?) {
    x?.touch() ?: Unit
}

suspend fun elvisSafeCallFallback(x: Holder?) {
    x?.touch() ?: touchTop()
}

private fun <T> runSuspend(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    runSuspend {
        unitIfBraced(true)
        unitIfBraced(false)
        unitIfUnbraced(true)
        unitIfUnbraced(false)
        unitIfExplicitTrailingUnit(true)
        unitIfExplicitTrailingUnit(false)
        unitIfElse(true)
        unitIfElse(false)
        exprUnitIf(true)
        exprUnitIf(false)
        exprUnitIfElse(true)
        exprUnitIfElse(false)
        elvisSafeCallUnit(Holder())
        elvisSafeCallUnit(null)
        elvisSafeCallFallback(Holder())
        elvisSafeCallFallback(null)
    }
    val x1 = runSuspend { exprIntIf(true) }
    val x2 = runSuspend { exprIntIf(false) }
    if (log != "a1;a2;a3;a4;a5;a6;a7;a8;t;t;f;i9;") return "Fail log: $log"
    if (x1 != 90 || x2 != 2) return "Fail ints: $x1 $x2"
    return "OK"
}

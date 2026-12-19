// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

suspend fun other(): Int = 1

fun consumeAny(value: Any?) {}

fun consumeInt(value: Int) {}

fun consumeString(value: String) {}

suspend fun tailUnitSameLine(): Unit {
    return suspendCoroutineUninterceptedOrReturn { c -> c.resume(Unit); COROUTINE_SUSPENDED }
}

suspend fun tailUnitMultiLine(): Unit {
    return (
        suspendCoroutineUninterceptedOrReturn { c ->
            c.resume(Unit)
            COROUTINE_SUSPENDED
        }
    )
}

suspend fun stateMachineUnitReturn(): Unit {
    other()
    return suspendCoroutineUninterceptedOrReturn { c ->
        c.resume(Unit)
        COROUTINE_SUSPENDED
    }
}

suspend fun valInitSameLineInt(): Int {
    val x: Int = suspendCoroutineUninterceptedOrReturn { c ->
        c.resume(40)
        COROUTINE_SUSPENDED
    }
    return x + 2
}

suspend fun valInitMultiLineInt(): Int {
    val x: Int =
        suspendCoroutineUninterceptedOrReturn { c ->
            c.resume(41)
            COROUTINE_SUSPENDED
        }
    return x + 1
}

suspend fun valInitMultiLineString(): String {
    val s: String =
        suspendCoroutineUninterceptedOrReturn { c ->
            c.resume("OK")
            COROUTINE_SUSPENDED
        }
    return s
}

suspend fun valInitMultiLineAny(): Any? {
    val a: Any? =
        suspendCoroutineUninterceptedOrReturn { c ->
            c.resume("any")
            COROUTINE_SUSPENDED
        }
    return a
}

suspend fun valInitMultiLineUnit(): Unit {
    val u: Unit =
        suspendCoroutineUninterceptedOrReturn { c ->
            c.resume(Unit)
            COROUTINE_SUSPENDED
        }
    consumeAny(u)
}

suspend fun callArgAny(): Unit {
    consumeAny(
        suspendCoroutineUninterceptedOrReturn<Any?> { c ->
            c.resume("argAny")
            COROUTINE_SUSPENDED
        }
    )
}

suspend fun callArgInt(): Unit {
    consumeInt(
        suspendCoroutineUninterceptedOrReturn<Int> { c ->
            c.resume(7)
            COROUTINE_SUSPENDED
        }
    )
}

suspend fun callArgString(): Unit {
    consumeString(
        suspendCoroutineUninterceptedOrReturn<String> { c ->
            c.resume("argStr")
            COROUTINE_SUSPENDED
        }
    )
}

suspend fun exprSameLineAdd(): Int {
    other()
    return suspendCoroutineUninterceptedOrReturn<Int> { c -> c.resume(9); COROUTINE_SUSPENDED } + 1
}

suspend fun exprMultiLineAdd(): Int {
    other()
    return suspendCoroutineUninterceptedOrReturn<Int> { c ->
        c.resume(9)
        COROUTINE_SUSPENDED
    } + 1
}

suspend fun exprMemberLength(): Int {
    other()
    return suspendCoroutineUninterceptedOrReturn<String> { c ->
        c.resume("abcd")
        COROUTINE_SUSPENDED
    }.length
}

suspend fun exprStringConcat(): String {
    other()
    return suspendCoroutineUninterceptedOrReturn<String> { c ->
        c.resume("O")
        COROUTINE_SUSPENDED
    } + "K"
}

private fun <T> runSuspend(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(
        Continuation(EmptyCoroutineContext) { r ->
            result = r
        }
    )
    return result!!.getOrThrow()
}

fun box(): String {
    if (runSuspend { tailUnitSameLine() } != Unit) return "fail tailUnitSameLine"
    if (runSuspend { tailUnitMultiLine() } != Unit) return "fail tailUnitMultiLine"
    if (runSuspend { stateMachineUnitReturn() } != Unit) return "fail stateMachineUnitReturn"
    if (runSuspend { valInitSameLineInt() } != 42) return "fail valInitSameLineInt"
    if (runSuspend { valInitMultiLineInt() } != 42) return "fail valInitMultiLineInt"
    if (runSuspend { valInitMultiLineString() } != "OK") return "fail valInitMultiLineString"
    if (runSuspend { valInitMultiLineAny() } != "any") return "fail valInitMultiLineAny"
    if (runSuspend { valInitMultiLineUnit() } != Unit) return "fail valInitMultiLineUnit"
    runSuspend { callArgAny() }
    runSuspend { callArgInt() }
    runSuspend { callArgString() }
    if (runSuspend { exprSameLineAdd() } != 10) return "fail exprSameLineAdd"
    if (runSuspend { exprMultiLineAdd() } != 10) return "fail exprMultiLineAdd"
    if (runSuspend { exprMemberLength() } != 4) return "fail exprMemberLength"
    if (runSuspend { exprStringConcat() } != "OK") return "fail exprStringConcat"
    return "OK"
}

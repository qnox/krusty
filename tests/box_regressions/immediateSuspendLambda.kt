// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn
import kotlin.coroutines.startCoroutine

private object Done : Continuation<String> {
    override val context: CoroutineContext get() = EmptyCoroutineContext
    var result: String = ""
    override fun resumeWith(result: Result<String>) {
        this.result = result.getOrThrow()
    }
}

fun builder(c: suspend () -> String): String {
    c.startCoroutine(Done)
    return Done.result
}

suspend fun suspendHere(): String = suspendCoroutineUninterceptedOrReturn { cont ->
    cont.resumeWith(Result.success("OK"))
    COROUTINE_SUSPENDED
}

suspend fun nonSuspending(): String = suspend {
    val x = "O"
    x + "K"
}()

suspend fun suspending(): String = suspend {
    val a = suspendHere()
    a
}()

suspend fun withParameter(): Int = (suspend { a: Int -> a + 1 })(41)

fun box(): String {
    val r1 = builder {
        suspend {}()
        suspendHere()
    }
    if (r1 != "OK") return "fail 1: $r1"

    val r2 = builder { nonSuspending() }
    if (r2 != "OK") return "fail 2: $r2"

    val r3 = builder { suspending() }
    if (r3 != "OK") return "fail 3: $r3"

    val r4 = builder {
        if (withParameter() == 42) "OK" else "fail"
    }
    if (r4 != "OK") return "fail 4: $r4"

    return "OK"
}

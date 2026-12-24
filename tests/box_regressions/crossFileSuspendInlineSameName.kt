// WITH_STDLIB
// FILE: Builders.kt
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn
import kotlin.coroutines.resume

suspend fun step(x: String): String =
    suspendCoroutineUninterceptedOrReturn { cont ->
        cont.resume(x)
        COROUTINE_SUSPENDED
    }

suspend inline fun prepareRequest(tag: String, mode: Int): String {
    val a = step(tag)
    val b = step("req$mode")
    return "$a+$b"
}

suspend inline fun prepareGet(tag: String, mode: Int): String {
    val a = step(tag)
    val b = step("get$mode")
    return "$a+$b"
}

// FILE: BuildersWithUrl.kt
suspend fun preGet(): String = prepareGet("z", 0)

suspend inline fun prepareGet(url: String, extra: String): String {
    val a = step("$url:$extra")
    val b = step("url")
    return "$a+$b"
}

// FILE: BuildersJvm.kt
suspend fun pre(): String = prepareRequest("p", 0)

suspend fun prepareRequest(url: String, extra: String): String =
    prepareRequest("$url:$extra", 2)

// FILE: Service.kt
class Service {
    suspend inline fun work(x: String): String {
        val prefix = step("svc:")
        return prefix + x
    }
}

// FILE: main.kt
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun callGet(): String = prepareGet("one", "d")
suspend fun callService(): String = Service().work("ok")

fun box(): String {
    var result = "FAIL"
    val block: suspend () -> String = {
        "${preGet()}|${callGet()}|${pre()}|${prepareRequest("r", "j")}|${callService()}"
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    val expected = "z+get0|one:d+url|p+req0|r:j+req2|svc:ok"
    return if (result == expected) "OK" else "FAIL: $result"
}

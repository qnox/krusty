// A suspend inline function's generic parameter receives a primitive argument. The expansion holds
// the argument boxed in the parameter's erased slot and hands that box to every reference consumer:
// a suspend call's `Any` parameter, a string template, and a suspend lambda's capture.
import kotlin.coroutines.*

suspend fun describe(value: Any): String = suspendCoroutine { it.resume("<$value>") }

suspend fun <R> scoped(block: suspend () -> R): R = block()

suspend inline fun <T : Any> render(value: T): String = describe(value) + value

suspend inline fun <T : Any> capture(value: T): String = scoped { "[" + value + "]" }

suspend fun renderInt(): String = render(1)

suspend fun renderChar(): String = render('c')

suspend fun captureLong(): String = capture(2L)

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = "fail"
    builder {
        val rendered = renderInt()
        result = rendered + renderChar() + captureLong()
    }
    return if (result == "<1>1<c>c[2]") "OK" else result
}

// A suspend lambda's frame keeps a `var` across a suspension, and the var's type names a type
// parameter of the function the lambda is written in: an ordinary generic function, and a generic
// inline function whose expansions all create the declaration's own lambda.
import kotlin.coroutines.*

class Box<T>(val value: T)

suspend fun <R> scoped(block: suspend () -> R): R = block()

suspend fun pause(value: String): String = suspendCoroutine { it.resume(value) }

suspend fun <T : Any> wrapped(value: T): String =
    scoped {
        var box: Box<T>? = null
        box = Box(value)
        pause("<") + box.value + pause(">")
    }

suspend inline fun <T : Any> inlineWrapped(value: T, suffix: String = "!"): String =
    scoped {
        var box: Box<T>? = null
        box = Box(value)
        pause("[") + box.value + pause("]") + suffix
    }

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = "fail"
    builder {
        val first = wrapped("a")
        val second = wrapped(1)
        val third = inlineWrapped("b")
        val fourth = inlineWrapped(StringBuilder("c"), "?")
        result = first + second + third + fourth
    }
    return if (result == "<a><1>[b]![c]?") "OK" else result
}

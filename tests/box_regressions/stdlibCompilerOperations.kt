// Operations only the compiler's own stdlib gives their meaning: `suspendCoroutine` inlines its
// block in place, and `trimIndent` on a constant is evaluated during compilation.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine
import kotlin.coroutines.suspendCoroutine

private var trace = ""

const val BANNER = """
    OK
""".trimIndent()

suspend fun value(input: String): String = suspendCoroutine { continuation ->
    trace = trace + input
    continuation.resume(trace)
}

fun box(): String {
    var result = "fail"
    suspend { value(BANNER) }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

// Operations only the compiler's own stdlib gives their meaning: `suspendCoroutine` inlines its
// block in place, `trimIndent` on a constant is evaluated during compilation, `enumEntries` reads
// the enum's entries, and `in` on a floating-point range compares the bounds.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine
import kotlin.coroutines.suspendCoroutine
import kotlin.enums.enumEntries

private var trace = ""

enum class Color { RED, GREEN }

fun inside(value: Double): Boolean = value in 1.0..2.0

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
    if (enumEntries<Color>().size != 2) return "enumEntries"
    if (!inside(1.5) || inside(3.0)) return "range"
    return result
}

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

@Target(AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.RUNTIME)
annotation class Tag(val value: String)

fun hold(block: () -> String): String = block()

fun runSuspend(block: suspend () -> String): String {
    var result = ""
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String {
    val parenthesized = hold(@Tag("parenthesized") { "OK" })
    val stored = @Tag("stored") { "!" }
    val suspendParenthesized = runSuspend(@Tag("suspendParenthesized") { "b" })
    val joined = suspendParenthesized
    return if (joined == "b" && stored() == "!") parenthesized else "joined=$joined"
}

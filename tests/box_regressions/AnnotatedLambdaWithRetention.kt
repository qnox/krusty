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
    val trailing = hold @Tag("trailing") { "O" }
    val parenthesized = hold(@Tag("parenthesized") { "K" })
    val stored = @Tag("stored") { "!" }
    val suspendTrailing = runSuspend @Tag("suspend") { "a" }
    val suspendParenthesized = runSuspend(@Tag("suspendParenthesized") { "b" })
    val suspendLiteral = runSuspend(suspend @Tag("suspendLiteral") { "c" })
    val joined = suspendTrailing + suspendParenthesized + suspendLiteral
    return if (joined == "abc" && stored() == "!") trailing + parenthesized else "joined=$joined"
}

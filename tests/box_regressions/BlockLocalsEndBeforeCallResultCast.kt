import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Source(val path: String)

class Outcome(val ok: Boolean)

fun <T> echo(source: Source, name: String, value: T): T = value

fun other(): Outcome = Outcome(false)

fun branch(flag: Boolean): String {
    val outcome =
        if (flag) {
            val source = Source("x")
            val name = source.path
            echo(source, name, Outcome(true))
        } else {
            other()
        }
    return if (outcome.ok) "yes" else "no"
}

suspend fun restore(source: Source, name: String): Outcome = Outcome(true)

suspend fun otherLater(): Outcome = Outcome(false)

suspend fun branchLater(flag: Boolean): String {
    val outcome =
        if (flag) {
            val source = Source("x")
            val name = source.path
            restore(source, name)
        } else {
            otherLater()
        }
    return if (outcome.ok) "yes" else "no"
}

fun box(): String {
    if (branch(true) != "yes") return "fail true branch"
    if (branch(false) != "no") return "fail false branch"
    var later = ""
    suspend { later = branchLater(true) + branchLater(false) }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (later != "yesno") return "fail suspending branches: $later"
    return "OK"
}

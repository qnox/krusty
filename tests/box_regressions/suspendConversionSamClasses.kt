// A function value that a `suspend` method of a functional interface receives is converted to the
// suspend function type first, and that converted value is what implements the interface.
import kotlin.coroutines.*

fun interface Answer {
    suspend fun get(): String
}

fun interface Action {
    suspend fun run()
}

fun constructed(value: () -> String): Answer = Answer(value)

fun passed(value: () -> String): Answer = take(value)

fun take(answer: Answer): Answer = answer

fun acted(value: () -> Unit): Action = Action(value)

fun <T> await(block: suspend () -> T): T {
    var result: T? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result!!
}

fun box(): String {
    var log = ""
    val value: () -> String = { "OK" }
    val first = constructed(value)
    val second = passed(value)
    val action = acted { log += "run" }
    await { action.run() }
    if (log != "run") return "log: $log"
    return await { if (first.get() == "OK") second.get() else "constructed" }
}

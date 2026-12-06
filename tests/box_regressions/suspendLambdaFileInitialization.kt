// FILE: State.kt
var events = ""
fun note(value: String) { events += "$value;" }

suspend fun noteSuspend(value: String) { note(value) }

// FILE: Callbacks.kt
val marker = run { note("initialized"); "top" }
class Holder {
    val action: suspend () -> Unit = {
        noteSuspend("entered")
        note(marker)
    }
}

// FILE: Main.kt
import kotlin.coroutines.*
fun box(): String {
    val holder = Holder()
    note("built")
    holder.action.startCoroutine(Continuation<Unit>(EmptyCoroutineContext) { it.getOrThrow() })
    note("finished")
    return if (events == "built;entered;initialized;top;finished;") "OK" else events
}

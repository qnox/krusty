// A class overriding a dependency interface's suspend member keeps the member's suspend shape on
// both sides of the runtime slot, and a suspend body whose nested block ends in a transfer
// completes through that block's value.
// MODULE: lib
interface Task {
    suspend fun run(x: Int): Int
}

// MODULE: main(lib)
import kotlin.coroutines.*

class Collector : Task {
    override suspend fun run(x: Int): Int {
        val inner = if (x > 0) { x + 1 } else { return -1 }
        return inner * 2
    }
}

fun drive(body: suspend () -> Int): Int {
    var result = Int.MIN_VALUE
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String {
    val task: Task = Collector()
    val positive = drive { task.run(3) }
    if (positive != 8) return "positive $positive"
    val negative = drive { task.run(-3) }
    if (negative != -1) return "negative $negative"
    return "OK"
}

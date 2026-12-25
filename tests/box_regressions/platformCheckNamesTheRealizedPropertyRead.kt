// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the null checks name a Java platform value (AtomicInteger, String.valueOf), which
// only the JVM has.
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.*

class Counter {
    private val ticks = AtomicInteger(3)
    private val label = java.lang.String.valueOf(7)

    fun direct(): Int = ticks.get() + label.length

    fun inLambda(): () -> Int = { ticks.get() + label.length }

    fun launch(block: suspend () -> Int): Int {
        var outcome = 0
        block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it.getOrThrow() })
        return outcome
    }

    fun inSuspendLambda(): Int = launch { ticks.get() + label.length }
}

fun box(): String {
    val counter = Counter()
    val total = counter.direct() + counter.inLambda()() + counter.inSuspendLambda()
    return if (total == 12) "OK" else "Fail: $total"
}

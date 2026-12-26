// A function that is not composable returns a composable lambda that captures a parameter, as its
// expression body or a `return` in its block. Each result is set as the content of a real
// composition and sees the value it captured.
// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: wasm-wasi is not a target of this program because the Compose runtime publishes
// no wasm-wasi KLIB; the same file runs on JVM, Native and wasm-js.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()

@Composable
fun Show(label: String) {
    log.add("Show($label)")
}

fun capturing(text: String): @Composable () -> Unit = { Show(text) }

fun returned(text: String): @Composable () -> Unit {
    return { Show("returned $text") }
}

object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val clock = BroadcastFrameClock()
    val recomposer = Recomposer(clock)
    val loop: suspend () -> Unit = { recomposer.runRecomposeAndApplyChanges() }
    loop.startCoroutine(Continuation(clock) {})
    val first = Composition(NoApplier, recomposer)
    first.setContent(capturing("a"))
    first.dispose()
    val second = Composition(NoApplier, recomposer)
    second.setContent(returned("b"))
    second.dispose()
    val expected = listOf("Show(a)", "Show(returned b)")
    if (log != expected) return "FAIL: $log"
    recomposer.cancel()
    return "OK"
}

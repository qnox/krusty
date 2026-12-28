// A vararg of composable function values passed to `listOf` is an array of the composable function
// type: storing the lambdas a function returns does not fail at run time.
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

fun captured(text: String): @Composable () -> Unit = { Show("captured $text") }

fun plain(): @Composable () -> Unit = { Show("plain") }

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
    val contents: List<@Composable () -> Unit> = listOf(captured("a"), plain())
    for (content in contents) {
        val composition = Composition(NoApplier, recomposer)
        composition.setContent(content)
        composition.dispose()
    }
    val expected = listOf("Show(captured a)", "Show(plain)")
    if (log != expected) return "FAIL: $log"
    recomposer.cancel()
    return "OK"
}

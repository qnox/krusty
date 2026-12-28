// A function that is not composable returns a composable lambda chosen by an `if`: one branch
// captures a parameter, the other captures nothing, as its expression body or a `return` in its
// block. Each result is set as the content of a real composition.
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

fun chosen(flag: Boolean, text: String): @Composable () -> Unit =
    if (flag) {
        { Show("captured $text") }
    } else {
        { Show("plain") }
    }

fun returned(flag: Boolean, text: String): @Composable () -> Unit {
    return if (flag) {
        { Show("returned $text") }
    } else {
        { Show("returned plain") }
    }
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
    first.setContent(chosen(true, "a"))
    first.dispose()
    val second = Composition(NoApplier, recomposer)
    second.setContent(chosen(false, "a"))
    second.dispose()
    val third = Composition(NoApplier, recomposer)
    third.setContent(returned(true, "b"))
    third.dispose()
    val fourth = Composition(NoApplier, recomposer)
    fourth.setContent(returned(false, "b"))
    fourth.dispose()
    val expected = listOf("Show(captured a)", "Show(plain)", "Show(returned b)", "Show(returned plain)")
    if (log != expected) return "FAIL: $log"
    recomposer.cancel()
    return "OK"
}

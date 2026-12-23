// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: krusty's own Compose pass does not run on KLIB targets yet; #5528, #5591, #5480
// and #5494 carry it, and this directive widens to `JVM, NATIVE, WASM_JS` when they land (the
// Compose runtime publishes no wasm-wasi KLIB). Until then kotlinc-native and kotlinc-wasm-js run
// this same file in `the_kotlinc_native_program_runs_the_compose_else_if_chain_regression` and
// `the_kotlinc_wasm_js_program_runs_the_compose_else_if_chain_regression`.
// An `else if` chain is one `when`: each branch gets its own replace group, so recomposing into
// another branch disposes the previous branch's composable and runs the new one's.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.snapshots.Snapshot
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()
val selector = mutableStateOf(0)

@Composable
fun Leaf(name: String) {
    log.add("Leaf($name)")
}

@Composable
fun Chain() {
    if (selector.value == 0) {
        Leaf("first")
    } else if (selector.value == 1) {
        Leaf("second")
    }
}

@Composable
fun Ladder() {
    if (selector.value == 0) {
        Leaf("a")
    } else if (selector.value == 1) {
        log.add("plain")
    } else {
        Leaf("c")
    }
}

@Composable
fun Screen() {
    Chain()
    Ladder()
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
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Screen() }
    if (log != listOf("Leaf(first)", "Leaf(a)")) return "FAIL initial: $log"
    log.clear()
    for (step in 1..2) {
        selector.value = step
        Snapshot.sendApplyNotifications()
        clock.sendFrame(step.toLong())
    }
    if (log != listOf("Leaf(second)", "plain", "Leaf(c)")) return "FAIL recompose: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

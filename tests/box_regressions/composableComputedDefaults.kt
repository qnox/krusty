// A composable function with computed, constant and known-stable-call default arguments runs
// under a real composition: a state write recomposes it, and each omitted default is evaluated by
// the defaults group of the call that runs the function.
// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()
var computed = 0

fun compute(): Int {
    computed++
    return 4
}

class Tracker(var count: Int)

@Composable
fun Both(label: String, size: Int = compute(), count: Int = label.length) {
    log.add("Both($label, $size, $count)")
}

@Composable
fun Tags(label: String, tags: List<String> = listOf("a", "b")) {
    log.add("Tags($label, ${tags.joinToString()})")
}

@Composable
fun Tracked(label: String, trackers: List<Tracker> = listOf(Tracker(1))) {
    log.add("Tracked($label, ${trackers.size})")
}

@Composable
fun Unused(label: String, size: Int = compute()) {}

@Composable
fun Idle(size: Int = compute()) {}

@Composable
fun Screen(label: String) {
    Both(label)
    Both(label, 9)
    Tags(label)
    Tracked(label)
    Unused(label)
    Idle()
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
    composition.setContent { Screen("a") }
    val expected = listOf("Both(a, 4, 1)", "Both(a, 9, 1)", "Tags(a, a, b)", "Tracked(a, 1)")
    if (log != expected) return "FAIL: $log"
    if (computed != 3) return "FAIL: computed $computed"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

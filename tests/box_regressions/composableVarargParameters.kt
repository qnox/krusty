// A composable function with a vararg parameter runs under a real composition: unused, read,
// primitive and member vararg parameters take the arguments of an empty, a single, a several and a
// spread call, and a state write recomposes them with the same or different elements.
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

@Composable
fun Unused(vararg labels: String) {}

@Composable
fun Read(count: Int, vararg labels: String) {
    log.add("Read($count, ${labels.joinToString()})")
}

@Composable
fun Total(vararg values: Int) {
    log.add("Total(${values.sum()})")
}

class Holder {
    @Composable
    fun Row(vararg labels: String) {
        log.add("Row(${labels.joinToString()})")
    }
}

@Composable
fun Screen(label: String, holder: Holder) {
    Unused()
    Unused(label)
    Read(0)
    Read(1, label)
    Read(2, label, "b")
    Read(3, *arrayOf(label, "spread"))
    Total()
    Total(1, 2, 3)
    holder.Row(label, "c")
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
    val holder = Holder()
    composition.setContent { Screen("a", holder) }
    val expected = listOf(
        "Read(0, )", "Read(1, a)", "Read(2, a, b)", "Read(3, a, spread)",
        "Total(0)", "Total(6)", "Row(a, c)",
    )
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

// A composable function with a vararg parameter runs under a real composition: unused, read
// and primitive vararg parameters take the arguments of an empty, a single, a several and a
// spread call, and each reads the elements it was given.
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

@Composable
fun Screen(label: String) {
    Unused()
    Unused(label)
    Read(0)
    Read(1, label)
    Read(2, label, "b")
    Read(3, *arrayOf(label, "spread"))
    Total()
    Total(1, 2, 3)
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
    val expected = listOf(
        "Read(0, )", "Read(1, a)", "Read(2, a, b)", "Read(3, a, spread)",
        "Total(0)", "Total(6)",
    )
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

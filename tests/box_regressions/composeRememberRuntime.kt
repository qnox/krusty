// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// JVM_TARGET: 11
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshots.Snapshot
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

private var calculations = 0
private val state = mutableStateOf(0)

@Composable
private fun Read(output: MutableList<String>) {
    val cached = remember {
        calculations++
        "cached"
    }
    output.add("$cached:${state.value}")
}

private object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val output = mutableListOf<String>()
    val clock = BroadcastFrameClock()
    val recomposer = Recomposer(clock)
    val loop: suspend () -> Unit = { recomposer.runRecomposeAndApplyChanges() }
    loop.startCoroutine(Continuation(clock) {})
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Read(output) }
    state.value = 1
    Snapshot.sendApplyNotifications()
    clock.sendFrame(0L)
    composition.dispose()
    recomposer.cancel()
    if (output != listOf("cached:0", "cached:1")) return "reads: $output"
    return if (calculations == 1) "OK" else "calculations: $calculations"
}

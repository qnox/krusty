// WITH_STDLIB
// WITH_COMPOSE
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.snapshots.Snapshot
import kotlin.coroutines.Continuation
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()
val count = mutableStateOf(0)

@Composable
fun Label(text: String) {
    log.add("Label($text)")
}

@Composable
fun Counter() {
    if (count.value % 2 == 0) {
        Label("even")
    } else {
        Label("odd")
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
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Counter() }
    if (log != listOf("Label(even)")) return "FAIL initial: $log"
    count.value = 1
    Snapshot.sendApplyNotifications()
    clock.sendFrame(0L)
    if (log != listOf("Label(even)", "Label(odd)")) return "FAIL recompose: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

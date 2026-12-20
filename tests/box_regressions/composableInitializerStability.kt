// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a composition on the KLIB targets needs the Compose runtime's dependency bodies
// closed for Native and wasm-js (#5692, #5979 and #6274 carry it); this directive widens to
// `JVM, NATIVE, WASM_JS` when they land (the Compose runtime publishes no wasm-wasi KLIB).
// A composable call passes a local declared as `val renderer: Renderer<String> = StringRenderer(..)`,
// whose stability kotlinc reads from the initializer, and a `var` local, whose stability it reads from
// the declared type. Recomposing the lambda that makes both calls must skip a call whose arguments did
// not change.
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
val tick = mutableStateOf(0)

interface Renderer<T> {
    fun render(value: T): String
}

class StringRenderer(private val prefix: String) : Renderer<String> {
    override fun render(value: String): String = prefix + value
}

@Composable
fun Show(renderer: Renderer<String>, text: String) {
    log.add("Show(${renderer.render(text)})")
}

@Composable
fun Tick(value: Int) {
    log.add("Tick($value)")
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
    val renderer: Renderer<String> = StringRenderer("val:")
    var mutable: Renderer<String> = StringRenderer("var:")
    composition.setContent {
        Tick(tick.value)
        Show(renderer, "a")
        Show(mutable, "b")
    }
    if (log != listOf("Tick(0)", "Show(val:a)", "Show(var:b)")) return "FAIL initial: $log"
    log.clear()
    tick.value = 1
    Snapshot.sendApplyNotifications()
    clock.sendFrame(1L)
    if (log != listOf("Tick(1)")) return "FAIL recompose: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

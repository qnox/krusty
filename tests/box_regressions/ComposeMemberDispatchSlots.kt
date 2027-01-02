// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: wasm-wasi is not a target of this program because the Compose runtime publishes
// no wasm-wasi KLIB; the same file runs on JVM, Native and wasm-js.
// A composable abstract member, its override and an interface member's override are dispatched through
// the base types: the plugin adds $composer and $changed to each, and every dispatch slot agrees on them.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()

interface Shape {
    @Composable
    fun label(suffix: String)
}

abstract class Base : Shape {
    @Composable
    abstract fun draw(times: Int)
}

class Derived : Base() {
    @Composable
    override fun draw(times: Int) {
        log.add("Derived.draw($times)")
    }

    @Composable
    override fun label(suffix: String) {
        log.add("Derived.label($suffix)")
    }
}

@Composable
fun Screen(base: Base, shape: Shape) {
    base.draw(1)
    shape.label("x")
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
    val derived = Derived()
    composition.setContent { Screen(derived, derived) }
    val expected = listOf("Derived.draw(1)", "Derived.label(x)")
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

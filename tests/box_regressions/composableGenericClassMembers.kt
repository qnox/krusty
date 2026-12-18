// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: wasm-wasi is not a target of this program because the Compose runtime publishes
// no wasm-wasi KLIB; the same file runs on JVM, Native and wasm-js.
// A composable member of a generic class takes its class's type parameters as it declares them, and a
// call through the generic interface reaches the override a subclass fixes the parameter with.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()

interface Renderer<T> {
    @Composable fun render(value: T)
    @Composable fun renderAll(values: List<T>)
}

class Recorder<T>(private val name: String) : Renderer<T> {
    @Composable override fun render(value: T) {
        log.add("$name.render($value)")
    }

    @Composable override fun renderAll(values: List<T>) {
        log.add("$name.renderAll($values)")
    }
}

class StringRecorder(private val name: String) : Renderer<String> {
    @Composable override fun render(value: String) {
        log.add("$name.render(${value.length})")
    }

    @Composable override fun renderAll(values: List<String>) {
        log.add("$name.renderAll(${values.size})")
    }
}

@Composable
fun renderThrough(renderer: Renderer<String>, value: String) {
    renderer.render(value)
    renderer.renderAll(listOf(value, value))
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
    val generic: Renderer<String> = Recorder("generic")
    val fixed: Renderer<String> = StringRecorder("fixed")
    composition.setContent {
        renderThrough(generic, "ab")
        renderThrough(fixed, "abc")
    }
    val expected = listOf(
        "generic.render(ab)", "generic.renderAll([ab, ab])", "fixed.render(3)", "fixed.renderAll(2)",
    )
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

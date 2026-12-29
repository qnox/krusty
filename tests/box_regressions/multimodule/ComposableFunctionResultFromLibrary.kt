// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: Compose Runtime does not publish a wasm-wasi KLIB.
// A function of a library returns a `@Composable` function type, which the Compose plugin widens in
// its declared result; a consumer composes what it returns.
// MODULE: lib
import androidx.compose.runtime.Composable

val log = ArrayList<String>()

@Composable
fun Mark(text: String) {
    log.add(text)
}

fun makeContent(text: String): @Composable () -> Unit = { Mark(text) }

// MODULE: main(lib)
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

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
    composition.setContent(makeContent("function"))
    composition.dispose()
    return if (log == listOf("function")) "OK" else "FAIL: $log"
}

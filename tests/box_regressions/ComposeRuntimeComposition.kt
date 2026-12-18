// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// A composition keeps its content in a lambda the Compose compiler wrote into one of the runtime's
// `ComposableSingletons` objects. The runtime library's IR declares those objects and its metadata
// does not, so linking a composition's constructor and `dispose` must read them from the IR.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    if (composition.isDisposed) return "FAIL a new composition is disposed"
    composition.dispose()
    if (!composition.isDisposed) return "FAIL dispose left the composition live"
    return "OK"
}

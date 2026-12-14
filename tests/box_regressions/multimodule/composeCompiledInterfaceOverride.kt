// TARGET_BACKEND: JVM_IR, JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: Compose Runtime does not publish a wasm-wasi KLIB.
// WITH_COMPOSE
// MODULE: library
// FILE: Library.kt
package compiled.dispatch

import androidx.compose.runtime.Composable

interface Renderer<T> {
    @Composable fun render(value: T)
}

class StringRenderer(private val record: (String) -> Unit) : Renderer<String> {
    @Composable override fun render(value: String) {
        record(value)
    }
}

@Composable
fun renderThroughInterface(renderer: Renderer<String>, value: String) {
    renderer.render(value)
}

// MODULE: main(library)
// FILE: Main.kt
package compiled.dispatch

import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

private object EmptyApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    var result = ""
    val renderer: Renderer<String> = StringRenderer { result += it }
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(EmptyApplier, recomposer)
    composition.setContent { renderThroughInterface(renderer, "OK") }
    composition.dispose()
    recomposer.cancel()
    return result
}

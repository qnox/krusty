// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// MODULE: library
// FILE: Text.kt
package text

import androidx.compose.runtime.Composable
import androidx.compose.runtime.ComposableTargetMarker

@ComposableTargetMarker(description = "text")
@Target(AnnotationTarget.FUNCTION, AnnotationTarget.TYPE)
@Retention(AnnotationRetention.BINARY)
annotation class TextTarget

@Composable
@TextTarget
fun Text(value: String, output: MutableList<String>) {
    output.add(value)
}

@Composable
fun WithContent(content: @Composable () -> Unit) {
    content()
}

// MODULE: main(library)
// FILE: Main.kt
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import text.Text
import text.WithContent

@Composable
private fun Screen(output: MutableList<String>) {
    WithContent { Text("from library", output) }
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
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Screen(output) }
    composition.dispose()
    recomposer.cancel()
    return if (output == listOf("from library")) "OK" else "calls: $output"
}

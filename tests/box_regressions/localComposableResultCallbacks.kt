// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// WITH_STDLIB
// WITH_COMPOSE

import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

private val results = mutableListOf<String>()

@Composable
private fun evaluate(callback: @Composable (Int) -> String): String = callback(5)

@Composable
private fun tail(): String = "tail"

private object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    composition.setContent {
        val first: @Composable () -> String = { "one" }
        val second: @Composable (Int) -> String = { "value:$it" }
        results.add(first())
        results.add(second(7))
        results.add(evaluate(second))
        results.add(evaluate {
            val nested: @Composable () -> String = { "nested" }
            results.add(nested())
            tail()
        })
    }
    composition.dispose()
    recomposer.cancel()
    return if (results == listOf("one", "value:7", "value:5", "nested", "tail")) "OK" else results.toString()
}

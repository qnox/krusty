// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
package screens

import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

private val results = mutableListOf<String>()

@Composable
fun Evaluate(block: @Composable () -> String): String = block()

@Composable
fun EvaluateSized(block: @Composable (Int) -> String): String = block(7)

@Composable
private fun Screen(prefix: String) {
    val first = Evaluate { "constant" }
    val second = EvaluateSized { size -> "$prefix:$size" }
    results.add(first)
    results.add(second)
}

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
    composition.setContent { Screen("result") }
    composition.dispose()
    recomposer.cancel()
    return if (results == listOf("constant", "result:7")) "OK" else results.toString()
}

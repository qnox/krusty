// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// PLATFORM-SPECIFIC: NATIVE and WASM_JS are not targets of this program yet: running a composition there lowers the
// Compose runtime's own bodies, which waits on capabilities that are not in this change (the follow-up adds both
// targets). WASM_WASI is not a target: the Compose runtime publishes no wasm-wasi KLIB, so no
// program on that lane can link it.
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
fun EvaluateMaybe(block: @Composable (Boolean) -> Int?): Int? = block(true)

@Composable
private fun Screen(prefix: String) {
    val first = Evaluate { "constant" }
    val second = EvaluateSized { size -> "$prefix:$size" }
    val third = EvaluateMaybe { present -> if (present) null else 9 }
    results.add(first)
    results.add(second)
    results.add(if (third == null) "absent" else "unexpected:$third")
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
    return if (results == listOf("constant", "result:7", "absent")) "OK" else results.toString()
}

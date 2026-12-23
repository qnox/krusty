// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// MODULE: library
// FILE: Entries.kt
package entries

import androidx.compose.runtime.Composable
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

@Composable
fun content(block: @Composable () -> String): String = block()

@Composable
fun content(block: @Composable (Int) -> String): String = block(2)

private fun run(block: suspend () -> String): String {
    var result = ""
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

@Composable
fun suspended(block: suspend () -> String): String = run(block)

@Composable
fun suspended(block: suspend (Int) -> String): String = run { block(4) }

@Composable
fun labels(vararg words: String): String = words.joinToString("")

// MODULE: main(library)
// FILE: Main.kt
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import entries.content
import entries.labels
import entries.suspended

private object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val values = mutableListOf<String>()
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    composition.setContent {
        val first: @Composable () -> String = { "one" }
        val second: @Composable (Int) -> String = { "two:" + it }
        val third: suspend () -> String = { "three" }
        val fourth: suspend (Int) -> String = { "four:" + it }
        values.add(content(first))
        values.add(content(second))
        values.add(suspended(third))
        values.add(suspended(fourth))
        values.add(labels("f", "ive"))
    }
    composition.dispose()
    recomposer.cancel()
    return if (values == listOf("one", "two:2", "three", "four:4", "five")) "OK" else "calls: $values"
}

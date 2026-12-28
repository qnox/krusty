// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// WITH_STDLIB
// WITH_COMPOSE

import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

private var seen = ""

private fun word(value: String): String {
    seen += value
    return value
}

private fun words(first: String, second: String): Array<String> = arrayOf(first, second)

@Composable
fun labels(vararg words: String): String = words.joinToString("")

private object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    seen = ""
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    composition.setContent {
        val empty = labels()
        val packed = labels(word("a"), word("b"))
        val spread = labels(word("c"), *words(word("d"), word("e")), word("f"))
        seen += "<$empty,$packed,$spread>"
    }
    composition.dispose()
    recomposer.cancel()
    return if (seen == "abcdef<,ab,cdef>") "OK" else seen
}

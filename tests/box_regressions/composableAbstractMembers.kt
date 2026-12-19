// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: wasm-wasi is not a target of this program because the Compose runtime publishes
// no wasm-wasi KLIB; the same file runs on JVM, Native and wasm-js.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

private interface Renderer {
    @Composable fun render(label: String)
    @Composable fun count(): Int
}

private class Printer(private val log: MutableList<String>) : Renderer {
    @Composable override fun render(label: String) {
        log.add(label)
    }

    @Composable override fun count(): Int = 3
}

private abstract class Screen {
    @Composable abstract fun content(label: String, count: Int)
}

private class Home(private val log: MutableList<String>) : Screen() {
    @Composable override fun content(label: String, count: Int) {
        log.add(label + count)
    }
}

private object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val log = mutableListOf<String>()
    val renderer: Renderer = Printer(log)
    val screen: Screen = Home(log)
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    composition.setContent {
        renderer.render("item")
        val total = renderer.count()
        screen.content("count=", total)
    }
    composition.dispose()
    recomposer.cancel()
    return if (log == listOf("item", "count=3")) "OK" else "unexpected calls: $log"
}

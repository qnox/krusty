// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable lambda's own `val` shares a number with a `val` of the function that creates the
// lambda: the lambda's inlined copy lives inside that function's body, with its locals numbered
// from the lambda's parameters. Reading a captured value of the owner finds the owner's one
// declaration of it, not the lambda's, so the call's `$changed` bits take their stability from
// the class the owner initialized it with, as kotlinc does.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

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

@Composable
private fun measure(): Int = 3

fun box(): String {
    val log = mutableListOf<String>()
    val screen: Screen = Home(log)
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(NoApplier, recomposer)
    composition.setContent {
        val total = measure()
        screen.content("count=", total)
    }
    composition.dispose()
    recomposer.cancel()
    return if (log == listOf("count=3")) "OK" else "unexpected calls: $log"
}

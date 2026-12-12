import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer

@Composable
fun Greeting(name: String) {
    println("Hello, " + name + "!")
}

private object PreviewApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun main() {
    val recomposer = Recomposer(BroadcastFrameClock())
    val composition = Composition(PreviewApplier, recomposer)
    composition.setContent { Greeting("Compose") }
    composition.dispose()
    recomposer.cancel()
}

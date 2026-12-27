import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import fixture.compiledproperty.Slots
import kotlin.coroutines.EmptyCoroutineContext

private class UnitApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun main() {
    val slots = Slots()
    var observed = 0
    val replacement: @Composable () -> Unit = { observed += 7 }
    val original = slots.content
    slots.content = replacement
    val readBack = slots.read()
    check(readBack === replacement && readBack !== original)
    slots.write(original)
    check(slots.content === original)
    val recomposer = Recomposer(EmptyCoroutineContext)
    val composition = Composition(UnitApplier(), recomposer)
    composition.setContent { readBack() }
    composition.dispose()
    recomposer.cancel()
    println(if (observed == 7) "OK" else "FAIL")
}

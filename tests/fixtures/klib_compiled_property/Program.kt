// WITH_STDLIB
// WITH_COMPOSE
// A library class stores a composable callback in a property and returns it from an ordinary method.
// Wasm's producer signs the property's field, getter result, setter operand and the reader's result
// with the composer and change mask in the callback's physical function type, so the consumer reads
// and writes the property directly and through the methods, then runs the stored callback in a real
// composition.
// MODULE: lib
import androidx.compose.runtime.Composable

class Slots {
    var content: @Composable () -> Unit = {}
    fun read(): @Composable () -> Unit = content
    fun write(value: @Composable () -> Unit) {
        content = value
    }
}

// MODULE: main(lib)
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.EmptyCoroutineContext

private class UnitApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val slots = Slots()
    var observed = 0
    val replacement: @Composable () -> Unit = { observed += 7 }
    val original = slots.content
    slots.content = replacement
    val readBack = slots.read()
    if (readBack !== replacement || readBack === original) return "FAIL read"
    slots.write(original)
    if (slots.content !== original) return "FAIL write"
    val recomposer = Recomposer(EmptyCoroutineContext)
    val composition = Composition(UnitApplier(), recomposer)
    composition.setContent { readBack() }
    composition.dispose()
    recomposer.cancel()
    return if (observed == 7) "OK" else "FAIL observed=$observed"
}

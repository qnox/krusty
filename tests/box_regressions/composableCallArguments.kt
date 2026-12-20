// A composable lambda passes values of the function that writes it into composable calls: a
// local, a computed argument whose stability is decided when it runs, an unstable computed
// argument for an interface parameter, and the receiver of a composable member. Each call runs
// under a real composition and sees the value it was given.
// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a composition on the KLIB targets needs the Compose runtime's dependency bodies
// closed for Native and wasm-js (#5692, #5979 and #6274 carry it); this directive widens to
// `JVM, NATIVE, WASM_JS` when they land (the Compose runtime publishes no wasm-wasi KLIB).
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()

class Model(var count: Int)

interface Shape {
    fun name(): String
}

class Circle(private val label: String) : Shape {
    override fun name(): String = label
}

class Printer {
    @Composable
    fun render(label: String) {
        log.add("render($label)")
    }
}

@Composable
fun Show(label: String, size: Int) {
    log.add("Show($label, $size)")
}

@Composable
fun Take(model: Model) {
    log.add("Take(${model.count})")
}

@Composable
fun Draw(shape: Shape) {
    log.add("Draw(${shape.name()})")
}

@Composable
fun Items(items: List<String>) {
    log.add("Items(${items.joinToString()})")
}

object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val clock = BroadcastFrameClock()
    val recomposer = Recomposer(clock)
    val loop: suspend () -> Unit = { recomposer.runRecomposeAndApplyChanges() }
    loop.startCoroutine(Continuation(clock) {})
    val composition = Composition(NoApplier, recomposer)
    val label = "a"
    val printer = Printer()
    val model = Model(5)
    val shape: Shape = Circle("c")
    val items = "x y".split(" ")
    composition.setContent {
        Show(label, 1)
        Show(label + shape.name(), 2)
        printer.render(label)
        Take(model)
        Take(Model(6))
        Draw(shape)
        Draw(Circle("d"))
        Items(items)
    }
    val expected = listOf(
        "Show(a, 1)", "Show(ac, 2)", "render(a)", "Take(5)", "Take(6)", "Draw(c)", "Draw(d)",
        "Items(x, y)",
    )
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

// A composable call used as an argument of a call that is not composable, of a library function,
// of a constructor, or of an operator runs in the body's own group, in source order, with its
// result passed on. The program runs under a real composition.
// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: wasm-wasi is not a target because the Compose runtime publishes no wasm-wasi KLIB.
// PLATFORM-SPECIFIC: wasm-wasi is not a target of this program because the Compose runtime publishes
// no wasm-wasi KLIB; the same file runs on JVM, Native and wasm-js.
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

val log = ArrayList<String>()

class Pair2(val a: Int, val b: Int)

fun record(value: Any) {
    log.add("record($value)")
}

fun twice(value: Int): Int = value * 2

@Composable
fun Next(value: Int): Int {
    log.add("Next($value)")
    return value + 1
}

@Composable
fun Name(value: Int): String {
    log.add("Name($value)")
    return "n$value"
}

@Composable
fun Screen(count: Int) {
    record(Next(count))
    record(twice(Next(count + 1)))
    val pair = Pair2(Next(1), Next(2))
    record(pair.a + pair.b)
    log.add(listOf(Name(1), Name(2)).joinToString())
    log.add("text ${Name(3)}")
    record(Next(Next(count)))
    if (count > 1) {
        record(Next(10))
    } else {
        record(Next(20))
    }
}

@Composable
fun Content(count: Int, content: @Composable () -> Unit) {
    content()
    record(Next(count))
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
    composition.setContent {
        Screen(5)
        Content(7) { record(Name(8)) }
    }
    val expected = listOf(
        "Next(5)", "record(6)",
        "Next(6)", "record(14)",
        "Next(1)", "Next(2)", "record(5)",
        "Name(1)", "Name(2)", "n1, n2",
        "Name(3)", "text n3",
        "Next(5)", "Next(6)", "record(7)",
        "Next(10)", "record(11)",
        "Name(8)", "record(n8)", "Next(7)", "record(8)",
    )
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}

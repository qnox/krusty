// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, WASM_JS
// A library's `@Composable` inline functions are serialized under the signature the Compose plugin
// widened them to (the composer and change mask follow the declared parameters). A consumer calls
// a top-level, a generic and a member one; each call runs the inlined body inside the consumer's
// composition and passes the callback it is given.
// MODULE: lib
import androidx.compose.runtime.Composable

val log = ArrayList<String>()

@Composable
fun Mark(text: String) {
    log.add(text)
}

@Composable
inline fun Twice(content: @Composable () -> Unit) {
    content()
    content()
}

@Composable
inline fun <T> With(value: T, content: @Composable (T) -> Unit) {
    content(value)
}

class Panel(val name: String) {
    @Composable
    inline fun Section(content: @Composable (String) -> Unit) {
        content(name)
    }
}

// MODULE: main(lib)
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

@Composable
fun Screen() {
    Twice { Mark("top") }
    With(42) { Mark("generic:$it") }
    Panel("side").Section { Mark("member:$it") }
}

fun box(): String {
    val clock = BroadcastFrameClock()
    val recomposer = Recomposer(clock)
    val loop: suspend () -> Unit = { recomposer.runRecomposeAndApplyChanges() }
    loop.startCoroutine(Continuation(clock) {})
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Screen() }
    val expected = listOf("top", "top", "generic:42", "member:side")
    if (log != expected) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}
